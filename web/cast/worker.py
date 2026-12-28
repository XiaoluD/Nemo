"""Private device-protocol worker. Original ticket/cache logic; no JCE/BK/EPG/Node fallback.

Serves the 26 channels the engine plays over the device protocol; the Node gateway decides
which of them actually come here (UHD by default, all of them when the admin opts in).

Listens on an ephemeral loopback port and exits when its owning Node process exits.
No login material is read. Device state belongs exclusively to this deployment.
"""
import base64
import datetime
import hashlib
import importlib.util
import json
import math
import os
import random
from pathlib import Path
import re
import signal
import socket
import struct
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

from concurrent.futures import ThreadPoolExecutor

from transport import install
from quality import install as install_quality

ROOT = Path(__file__).resolve().parent
# The engine hard-codes a 60 s ticket and drops it the moment a refresh fails. Measured
# 2026-12-12 (fresh device identity): one channel at one ticket a minute never failed, while
# three channels together got `VDN ... "内部错误" error_code 3` for two tickets every ~4 minutes
# (2 of ~12), each a ~1 minute 503 and 13-14 skipped segments. The signed address itself lives
# for hours, and an address that really expired answers 403, which already makes the engine
# fetch a new ticket. So: re-ticket every 10 minutes, keep playing the previous address while
# a refresh fails (refreshed in the background, retried once a minute), for up to 30 minutes.
TICKET_TIMING = {'cache_ttl': 600.0, 'stale_while_refresh_ttl': 1800.0, 'refresh_error_cooldown': 60.0}
CHANNELS = frozenset((
    'cctv1', 'cctv2', 'cctv3', 'cctv4', 'cctv5', 'cctv5p', 'cctv7', 'cctv8', 'cctv9', 'cctv10',
    'cctv11', 'cctv12', 'cctv13', 'cctv14', 'cctv15', 'cctv16', 'cctv17',
    'cctv4k', 'cctv164k', 'cctv8k', 'cgtn', 'cgtnfr', 'cgtnru', 'cgtnar', 'cgtnes', 'cgtndoc'))

# 央视频回看（2026-12-27）：bkliveinfo 带过去的 playbacktime 会回 7 天内该时刻的时移流，
# 但每次只给 5 个分片（约 25 秒）。分片文件名里的序号递增 1 就是下一片，同一 vkey 对
# 过去任意时刻都有效（直到直播边缘），所以拿两个锚点算出每片实际时长，就能拼出整档节目
# 的 VOD 清单给 mpv 播。CCTV11/12/13 与 CGTN 六套被版权方拦（iretcode 12），不列入。
CATCHUP_CHANNELS = frozenset((
    'cctv1', 'cctv2', 'cctv3', 'cctv4', 'cctv5', 'cctv5p', 'cctv7', 'cctv8', 'cctv9', 'cctv10',
    'cctv14', 'cctv15', 'cctv16', 'cctv17', 'cctv4k', 'cctv164k', 'cctv8k'))
CATCHUP_DAYS = 7
CATCHUP_MAX_SPAN = 6 * 3600     # 单次回看最长 6 小时（春晚这类 4.5h 长档也够），防异常参数把清单撑爆
CATCHUP_EDGE = 5                # 距直播边缘至少留 5 秒（再晚的分片上游还没落盘）
CATCHUP_TTL = 20.0              # 同一档节目清单缓存 20 秒（mpv 起播/重载会连拉几次）
CATCHUP_CACHE_SIZE = 32
# 回看 CDN 的 IPv6 边缘不稳（2026-12-28 本机实测）：该域名的 A 记录被黑洞、只能走 IPv6
# （2402:4e00:c025:ff29::10，30 ms 建连），但单条连接传到 64–245 KB 就被对端 reset——无
# Range 的整片下载 6/6 断；≤128 KiB 的有界 Range 稳定成功；同一网络访问其它 IPv6 站点
# 下 3 MB 正常；同一台机器 IPv4 站点 15/15 正常。所以回看清单/分片取流都重试，分片改由
# worker 中继（/catchup.ts?=<b64url>）并按 256 KiB 切片并发取、单片失败再试——mpv 只连回环，
# 和直播走引擎自带的 /proxy.ts 是同一思路。
CATCHUP_ATTEMPTS = 4
CATCHUP_RETRY_DELAY = 0.15
CATCHUP_SEG_TIMEOUT = 20.0
CATCHUP_CHUNK = 256 * 1024
CATCHUP_PARALLEL = 4
CATCHUP_CHUNK_ATTEMPTS = 4


class CatchupError(Exception):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status
        self.message = message


def _open_retry(make_request, timeout, attempts=CATCHUP_ATTEMPTS):
    """urlopen + 瞬时故障重试：连接被重置/超时是 URLError/OSError，HTTPError 不重试。"""
    last = None
    for attempt in range(attempts):
        try:
            return urllib.request.urlopen(make_request(), timeout=timeout)
        except urllib.error.HTTPError:
            raise
        except (urllib.error.URLError, OSError) as err:
            last = err
            if attempt + 1 < attempts:
                time.sleep(CATCHUP_RETRY_DELAY)
    raise last if last is not None else OSError('catchup request failed')


def _catchup_proxy_base(engine):
    """worker 自己的回环地址（回看分片中继用）；没起服务（单测直调）时返回 ''。"""
    host = getattr(engine, 'server_host', None)
    port = getattr(engine, 'server_port', None)
    if host not in ('127.0.0.1', '127.0.0.2') or not port:
        return ''
    return 'http://%s:%d' % (host, port)


def _b64url_encode(text):
    return base64.urlsafe_b64encode(text.encode('utf-8')).decode('ascii').rstrip('=')


def _b64url_decode(token):
    pad = '=' * (-len(token) % 4)
    return base64.urlsafe_b64decode(token + pad).decode('utf-8')


def _catchup_get(url, base_headers, start=None, end=None):
    """回看上游单次请求 + 重试；start/end 非 None 时带 Range（有界区间才稳，见 CATCHUP_CHUNK）。"""
    headers = dict(base_headers)
    if start is not None:
        headers['Range'] = 'bytes=%d-%d' % (start, end)
    last = None
    for attempt in range(CATCHUP_CHUNK_ATTEMPTS):
        try:
            req = urllib.request.Request(url, headers=headers)
            with urllib.request.urlopen(req, timeout=CATCHUP_SEG_TIMEOUT) as resp:
                return resp.status, resp.headers, resp.read()
        except urllib.error.HTTPError:
            raise
        except (urllib.error.URLError, OSError) as err:
            last = err
            if attempt + 1 < CATCHUP_CHUNK_ATTEMPTS:
                time.sleep(CATCHUP_RETRY_DELAY)
    raise last if last is not None else OSError('catchup segment request failed')


def _serve_catchup_segment(handler, query, head_only):
    """回看分片中继：mpv → 回环 → 这里按 256 KiB 切片并发向上游取，拼齐后整段回给 mpv。

    上游单连接传不过 ~128 KiB（见常量处注释），所以不直接流式透传；mpv 的 Range（拖动）
    也折算成要取的区间，最后按 206 + Content-Range 回。
    """
    token = query[1:] if query.startswith('=') else ''
    try:
        url = _b64url_decode(token)
    except Exception:
        url = ''
    if not url.startswith('https://') or '.cctv.' not in url:
        return handler._send(400, '回看分片地址无效', 'text/plain; charset=utf-8', head_only=head_only)
    base_headers = {'User-Agent': 'qqlive', 'Referer': 'https://live.cctv.cn/', 'Accept': '*/*'}
    want_start, want_end = 0, None
    client_range = (handler.headers.get('Range') or '').strip()
    if client_range:
        match = re.match(r'bytes=(\d+)-(\d*)$', client_range)
        if match:
            want_start = int(match.group(1))
            want_end = int(match.group(2)) if match.group(2) else None
            if want_end is not None and want_end < want_start:
                want_start, want_end = 0, None
                client_range = ''
        else:
            client_range = ''   # 多段 Range 之类不支持，按无 Range 整片回
    fail = lambda msg: handler._send(502, msg, 'text/plain; charset=utf-8', head_only=head_only)
    # 客户端只要小区间（mpv 探测/拖动）时第一片就按它要的大小取，不要白拉 256 KiB
    first_end = want_start + CATCHUP_CHUNK - 1
    if client_range and want_end is not None:
        first_end = min(first_end, want_end)
    try:
        status, headers, first = _catchup_get(url, base_headers, want_start, first_end)
    except urllib.error.HTTPError as err:
        return handler._send(err.code if err.code in (403, 404, 416) else 502,
                             '回看分片请求失败（HTTP %s）' % err.code,
                             'text/plain; charset=utf-8', head_only=head_only)
    except (urllib.error.URLError, OSError):
        return fail('回看分片取流失败，请稍后再试')
    ctype = headers.get('Content-Type') or 'video/mp2t'
    total_match = re.search(r'/(\d+)\s*$', headers.get('Content-Range') or '')
    ranged = status == 206 and total_match is not None
    total = int(total_match.group(1)) if ranged else len(first)
    if want_start >= total:
        return handler._send(416, '', 'text/plain; charset=utf-8', head_only=head_only,
                             extra_headers={'Content-Range': 'bytes */%d' % total})
    end = total - 1 if want_end is None else min(want_end, total - 1)
    if ranged:
        body = first[:end - want_start + 1]
        covered = want_start + len(first)
        spans = [(lo, min(lo + CATCHUP_CHUNK - 1, end)) for lo in range(covered, end + 1, CATCHUP_CHUNK)]
        if spans:
            def fetch_span(span):
                lo, hi = span
                st, _hd, data = _catchup_get(url, base_headers, lo, hi)
                return data if st == 206 else data[lo:hi + 1]

            try:
                with ThreadPoolExecutor(max_workers=CATCHUP_PARALLEL) as pool:
                    body += b''.join(pool.map(fetch_span, spans))
            except urllib.error.HTTPError as err:
                return fail('回看分片请求失败（HTTP %s）' % err.code)
            except (urllib.error.URLError, OSError):
                return fail('回看分片取流失败，请稍后再试')
    else:
        # 上游忽略了 Range（或本来就没带）：手里就是整片，本地切出要的区间
        body = first[want_start:end + 1]
    if len(body) != end - want_start + 1:
        return fail('回看分片长度异常')
    extra = {'Access-Control-Allow-Origin': '*', 'Accept-Ranges': 'bytes', 'Cache-Control': 'no-store'}
    if client_range:
        extra['Content-Range'] = 'bytes %d-%d/%d' % (want_start, end, total)
        return handler._send(206, body, ctype, head_only=head_only, extra_headers=extra)
    return handler._send(200, body, ctype, head_only=head_only, extra_headers=extra)


def make_catchup_playlist(engine):
    """返回 playlist(slug, start, end)：拼一整档节目的绝对地址 VOD 清单。"""
    meta = {slug: (sid, pid, defn) for slug, _name, sid, pid, defn in engine.DEFAULT_CHANNELS}
    cache = {}
    lock = threading.Lock()

    def request_playurl(slug, at):
        sid, pid, defn = meta[slug]
        token = engine._ckey(sid)
        # 参数表与引擎 bk_playurls 保持一致，只把 playbacktime 换成要回看的时刻
        query = urllib.parse.urlencode({
            'atime': '120', 'livepid': pid, 'cnlid': sid, 'appVer': engine._CK_APPVER,
            'app_version': '300090', 'caplv': '1', 'cmd': '2', 'defn': defn, 'device': 'iPhone',
            'encryptVer': '4.2', 'getpreviewinfo': '0', 'hevclv': '0', 'lang': 'zh-Hans_CN',
            'livequeue': '0', 'logintype': '1', 'nettype': '1', 'newnettype': '1',
            'newplatform': str(engine._CK_PLATFORM), 'platform': str(engine._CK_PLATFORM),
            'sdtfrom': 'v3021', 'spacode': '23', 'spaudio': '1', 'spdemuxer': '6', 'spdrm': '2',
            'spdynamicrange': '1', 'spflv': '1', 'spflvaudio': '1', 'sphdrfps': '60', 'sphttps': '1',
            'spvcode': engine._BK_H264, 'spvideo': '4', 'stream': '1', 'system': '1',
            'sysver': 'ios18.2.1', 'uhd_flag': '1' if defn == 'uhd' else '0',
            'cKey': token['cKey'], 'guid': token['guid'], 'fntick': str(token['ts']),
            'flowid': token['flowId'], 'playbacktime': str(int(at)),
        })
        req = urllib.request.Request('https://bkliveinfo.ysp.cctv.cn/?' + query,
                                     headers={'User-Agent': 'qqlive', 'Accept': 'application/json'})
        try:
            with _open_retry(lambda: req, 8) as resp:
                data = json.loads(resp.read().decode('utf-8', 'replace'))
        except (urllib.error.URLError, OSError, ValueError):
            raise CatchupError(502, '回看取流失败，请稍后再试')
        try:
            code = int(data.get('iretcode', -1))
        except (TypeError, ValueError):
            code = -1
        if code == 12:
            raise CatchupError(403, '该时段不支持回看（版权限制）')
        if code != 0:
            raise CatchupError(502, '回看取流失败（%s）' % code)
        url = data.get('playurl')
        if not url:
            raise CatchupError(502, '回看取流失败（无播放地址）')
        return url

    def fetch_playlist(url):
        req = urllib.request.Request(url, headers={
            'User-Agent': 'qqlive', 'Referer': 'https://live.cctv.cn/', 'Accept': '*/*'})
        try:
            with _open_retry(lambda: req, 10) as resp:
                return resp.read().decode('utf-8', 'replace'), resp.geturl()
        except urllib.error.HTTPError as err:
            if err.code in (403, 404):
                raise CatchupError(err.code, '该时段不支持回看')
            raise CatchupError(502, '回看清单请求失败（HTTP %s）' % err.code)
        except (urllib.error.URLError, OSError):
            raise CatchupError(502, '回看清单请求失败，请稍后再试')

    def parse_anchor(slug, at):
        text, final = fetch_playlist(request_playurl(slug, at))
        seq_match = re.search(r'#EXT-X-MEDIA-SEQUENCE:(\d+)', text)
        if not seq_match:
            raise CatchupError(502, '回看清单异常')
        pdt = None
        seg_url = None
        pdt0 = None
        for line in text.splitlines():
            line = line.strip()
            if line.startswith('#EXT-X-PROGRAM-DATE-TIME:'):
                pdt = line.split(':', 1)[1]
            elif line and not line.startswith('#'):
                seg_url = urllib.parse.urljoin(final, line)
                pdt0 = pdt
                break
        if not seg_url or not pdt0:
            raise CatchupError(502, '回看清单异常')
        parts = urllib.parse.urlsplit(seg_url)
        seg_match = re.search(r'(\d+)\.ts$', parts.path)
        if not seg_match:
            raise CatchupError(502, '回看分片地址异常')
        try:
            pdt_unix = int(datetime.datetime.fromisoformat(pdt0).timestamp())
        except ValueError:
            raise CatchupError(502, '回看清单时间异常')
        return {
            'seq': int(seq_match.group(1)), 'pdt': pdt_unix,
            'prefix': parts.path[:seg_match.start()],
            'query': parts.query, 'scheme': parts.scheme, 'netloc': parts.netloc,
        }

    def build(slug, start, end):
        now = int(time.time())
        if start < now - CATCHUP_DAYS * 86400 + 300:
            raise CatchupError(410, '仅支持最近 7 天回看')
        if start > now + 5:
            raise CatchupError(400, '回看时间无效')
        end = min(end, now - CATCHUP_EDGE)
        if end <= start + 10:
            end = min(now - CATCHUP_EDGE, start + 30)
        if end <= start:
            raise CatchupError(400, '回看时间无效')
        end = min(end, start + CATCHUP_MAX_SPAN)
        first = parse_anchor(slug, start)
        try:
            last = parse_anchor(slug, end - 2)
        except CatchupError:
            last = None
        if last and last['seq'] > first['seq'] and last['pdt'] > first['pdt']:
            count = last['seq'] - first['seq']
            rate = (last['pdt'] - first['pdt']) / count
            if not 2.0 <= rate <= 10.0:
                rate = 5.35
        else:
            rate = 5.35
            count = max(1, int(round((end - start) / rate)))
        duration = round(rate, 3)
        tz = datetime.datetime.now().astimezone().tzinfo
        lines = [
            '#EXTM3U', '#EXT-X-VERSION:3',
            '#EXT-X-TARGETDURATION:%d' % max(1, math.ceil(rate)),
            '#EXT-X-MEDIA-SEQUENCE:0', '#EXT-X-PLAYLIST-TYPE:VOD',
        ]
        proxy_base = _catchup_proxy_base(engine)
        for index in range(count):
            seq = first['seq'] + index
            ts = first['pdt'] + int(round(index * rate))
            iso = datetime.datetime.fromtimestamp(ts, tz).isoformat(timespec='seconds')
            direct = urllib.parse.urlunsplit((
                first['scheme'], first['netloc'], '%s%d.ts' % (first['prefix'], seq), first['query'], ''))
            seg = proxy_base + '/catchup.ts?=' + _b64url_encode(direct) if proxy_base else direct
            lines.append('#EXT-X-PROGRAM-DATE-TIME:' + iso)
            lines.append('#EXTINF:%.3f,' % duration)
            lines.append(seg)
        lines.append('#EXT-X-ENDLIST')
        return '\n'.join(lines) + '\n'

    def playlist(slug, start, end):
        key = (slug, start, end)
        now = time.time()
        with lock:
            hit = cache.get(key)
            if hit and hit[0] > now:
                return hit[1]
        body = build(slug, start, end)
        with lock:
            if len(cache) >= CATCHUP_CACHE_SIZE:
                oldest = min(cache, key=lambda k: cache[k][0])
                cache.pop(oldest, None)
            cache[key] = (now + CATCHUP_TTL, body)
        return body

    return playlist


# ---------------------------------------------------------------------------
# Fast DNS for the control plane (Windows, 2026-12-27).
#
# Measured on the Windows box: every uncached system getaddrinfo() takes ~5 s (the
# router forwarder at 192.168.128.1 is slow for the *.cctv.cn CNAME targets such as
# livews-*.cctv.cn.wsdvs.com), and the DDoS-scrubbed CNAMEs come back with TTL=1 so
# the OS cache never keeps them. A cold cast start made ~10 lookups (~70 s) and blew
# past mpv's 40 s first-frame budget - "cast keeps failing to connect".
# Plain UDP queries to public resolvers answer in ~10 ms here, so on Windows we
# resolve A records ourselves (CNAME chain followed, TTL-capped result cache) and
# fall back to the system resolver whenever the UDP path fails. Off Windows this is
# a no-op: the platform resolvers there are fine.
# ---------------------------------------------------------------------------
DNS_SERVERS = ('223.5.5.5', '223.6.6.6', '119.29.29.29', '114.114.114.114')
DNS_QUERY_TIMEOUT = 1.5
DNS_CACHE_MIN_TTL = 30.0
DNS_CACHE_MAX_TTL = 300.0
# 快路径只解析 A 记录（IPv4），但有些 CDN 域名是 IPv4 被黑洞、IPv6 才通：
# 2026-12-28 回看全挂——`tlivecloud-playback-cdn.ysp.cctv.cn` 的 A 记录 60.255.151.218
# 建连 6 s 超时，AAAA 记录 2402:4e00:c025:ff29::10 30 ms 就通，系统解析把 IPv6 排前面所以
# 原本能播；fast DNS 只给 IPv4，10 s 读超时后 502「回看清单请求失败」。所以连接也接管：
# 快路径 IPv4 限时 1 s 试连，全失败就把域名记进「快路径不可用」表、退回系统解析（可带回
# IPv6），10 分钟内该域名直接走系统解析（本机系统 DNS 温缓存 20 ms，只有冷查询才慢）。
FAST_CONNECT_TIMEOUT = 1.0
FAST_BAD_TTL = 600.0

_dns_ip_cache = {}
_dns_ip_lock = threading.Lock()
_dns_bad_until = {}


def _dns_read_name(data, off):
    labels = []
    while True:
        if off >= len(data):
            raise ValueError('dns name out of range')
        length = data[off]
        if length == 0:
            return '.'.join(labels), off + 1
        if length & 0xC0 == 0xC0:
            ptr = ((length & 0x3F) << 8) | data[off + 1]
            tail, _ = _dns_read_name(data, ptr)
            labels.append(tail)
            return '.'.join(labels), off + 2
        labels.append(data[off + 1:off + 1 + length].decode('ascii', 'replace'))
        off += 1 + length


def _dns_query_a(name, deadline):
    """Ask every resolver at once, take the first reply for our transaction id."""
    tid = random.randint(0, 0xFFFF)
    labels = b''.join(bytes([len(part)]) + part.encode('ascii') for part in name.strip('.').split('.') if part)
    query = struct.pack('!HHHHHH', tid, 0x0100, 1, 0, 0, 0) + labels + b'\x00' + struct.pack('!HH', 1, 1)
    sock = None
    try:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        for server in DNS_SERVERS:
            try:
                sock.sendto(query, (server, 53))
            except OSError:
                pass
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                return None
            sock.settimeout(left)
            try:
                data, _ = sock.recvfrom(2048)
            except (socket.timeout, OSError):
                return None
            if len(data) < 12 or data[:2] != query[:2] or not (struct.unpack('!H', data[2:4])[0] & 0x8000):
                continue
            flags, qdcount, ancount = struct.unpack('!HHH', data[2:8])
            if flags & 0x000F:
                return '', []
            off = 12
            for _ in range(qdcount):
                _, off = _dns_read_name(data, off)
                off += 4
            cname = ''
            ips = []
            for _ in range(ancount):
                _, off = _dns_read_name(data, off)
                rtype, _rclass, ttl, rdlen = struct.unpack('!HHIH', data[off:off + 10])
                off += 10
                if rtype == 1 and rdlen == 4:
                    ips.append((socket.inet_ntoa(data[off:off + 4]), ttl))
                elif rtype == 5:
                    cname, _ = _dns_read_name(data, off)
                off += rdlen
            return cname, ips
    except (OSError, ValueError, struct.error):
        return None
    finally:
        if sock is not None:
            sock.close()


def _dns_resolve_ipv4(host, timeout=DNS_QUERY_TIMEOUT):
    name = host.rstrip('.')
    deadline = time.monotonic() + timeout
    for _ in range(4):
        answer = _dns_query_a(name, deadline)
        if answer is None:
            return None
        cname, ips = answer
        if ips:
            return ips
        cname = cname.strip('.')
        if not cname or cname.lower() == name.lower():
            return None
        name = cname
    return None


def install_fast_dns():
    if sys.platform != 'win32':
        return
    original = socket.getaddrinfo
    if getattr(original, '_nemo_fast_dns', False):
        return
    numeric = getattr(socket, 'AI_NUMERICHOST', 0)

    def fast(host, port, family=0, type=0, proto=0, flags=0):
        if not host or (flags & numeric) or family not in (0, socket.AF_INET):
            return original(host, port, family, type, proto, flags)
        if isinstance(host, bytes):
            try:
                host = host.decode('ascii')
            except UnicodeDecodeError:
                return original(host, port, family, type, proto, flags)
        # Literal addresses (127.0.0.2, 127.0.0.1, ...) never go to DNS; probing them over UDP
        # would just burn the whole timeout budget on an NXDOMAIN round trip.
        try:
            socket.inet_aton(host)
            return original(host, port, family, type, proto, flags)
        except OSError:
            pass
        try:
            portnum = int(port)
        except (TypeError, ValueError):
            return original(host, port, family, type, proto, flags)
        now = time.monotonic()
        with _dns_ip_lock:
            known_bad = _dns_bad_until.get(host.lower(), 0.0) > now
            hit = _dns_ip_cache.get(host.lower())
        if known_bad:
            # 系统解析本身会再进 getaddrinfo（connect 兜底调 original_connect），必须锁外调用
            return original(host, port, family, type, proto, flags)
        if hit and hit[0] > now:
            resolved = hit[1]
        else:
            resolved = _dns_resolve_ipv4(host)
            if not resolved:
                return original(host, port, family, type, proto, flags)
            ttl = min(max(max(t for _, t in resolved), DNS_CACHE_MIN_TTL), DNS_CACHE_MAX_TTL)
            with _dns_ip_lock:
                if len(_dns_ip_cache) > 256:
                    for stale in [k for k, v in _dns_ip_cache.items() if v[0] <= now]:
                        _dns_ip_cache.pop(stale, None)
                _dns_ip_cache[host.lower()] = (now + ttl, resolved)
        socktype = type or socket.SOCK_STREAM
        sockproto = proto or socket.IPPROTO_TCP
        return [(socket.AF_INET, socktype, sockproto, '', (ip, portnum)) for ip, _ in resolved]

    fast._nemo_fast_dns = True
    socket.getaddrinfo = fast

    # 连接层兜底（见 FAST_CONNECT_TIMEOUT 注释）：urllib/http.client 都走
    # socket.create_connection。快路径拿到的 IPv4 先限时试连；都连不上就把域名标坏，
    # 交给系统解析重新来（系统解析会同时给出 IPv6，且 getaddrinfo 里已对接坏域名放行）。
    original_connect = socket.create_connection
    if getattr(original_connect, '_nemo_fast_dns', False):
        return
    default_timeout = getattr(socket, '_GLOBAL_DEFAULT_TIMEOUT', None)

    def connect(address, timeout=default_timeout, source_address=None, **kwargs):
        host = address[0] if isinstance(address, tuple) and address else None
        if not isinstance(host, str) or not host:
            return original_connect(address, timeout, source_address, **kwargs)
        try:
            socket.inet_aton(host)
            return original_connect(address, timeout, source_address, **kwargs)
        except OSError:
            pass
        now = time.monotonic()
        with _dns_ip_lock:
            known_bad = _dns_bad_until.get(host.lower(), 0.0) > now
        if known_bad:
            # 锁外调：original_connect 会再走 getaddrinfo → fast → 同一把锁
            return original_connect(address, timeout, source_address, **kwargs)
        try:
            infos = socket.getaddrinfo(host, address[1], 0, socket.SOCK_STREAM)
        except OSError:
            return original_connect(address, timeout, source_address, **kwargs)
        # 只有「快路径给的纯 IPv4 列表」才在这里试；退回系统解析的结果（可能含 IPv6）
        # 或空结果都原样交给标准实现。
        if not infos or any(info[0] != socket.AF_INET for info in infos):
            return original_connect(address, timeout, source_address, **kwargs)
        budget = FAST_CONNECT_TIMEOUT
        if timeout not in (None, default_timeout):
            try:
                budget = min(budget, max(0.1, float(timeout)))
            except (TypeError, ValueError):
                pass
        for family, socktype, proto, _canon, sockaddr in infos:
            sock = None
            try:
                sock = socket.socket(family, socktype, proto)
                if source_address:
                    sock.bind(source_address)
                sock.settimeout(budget)
                sock.connect(sockaddr)
                sock.settimeout(None if timeout is default_timeout else timeout)
                return sock
            except OSError:
                if sock is not None:
                    sock.close()
        with _dns_ip_lock:
            if len(_dns_bad_until) > 256:
                for stale in [k for k, v in _dns_bad_until.items() if v <= now]:
                    _dns_bad_until.pop(stale, None)
            _dns_bad_until[host.lower()] = now + FAST_BAD_TTL
        return original_connect(address, timeout, source_address, **kwargs)

    connect._nemo_fast_dns = True
    socket.create_connection = connect


# ---------------------------------------------------------------------------
# Loopback host for the media server (Windows, 2026-12-27).
#
# This Windows box runs a WFP filter driver (AdGuard) that randomly resets HTTP connections
# addressed to 127.0.0.1 (~20% of them; static_server.rs self-checks and falls back to
# 127.0.0.2 for the page assets for the same reason). mpv follows our 302 to the worker's
# playlist and then reloads the playlist and fetches every segment from that address, so a
# single reset kills the HLS session ("Failed to reload playlist") seconds after the first
# frame. Probe the candidates and bind the first clean one; the listening line reports it
# back to Rust, which health-checks and redirects to the same host.
# ---------------------------------------------------------------------------
LOOPBACK_CANDIDATES = ('127.0.0.1', '127.0.0.2')
LOOPBACK_PROBE_ROUNDS = 24


def _loopback_clean(host, rounds=LOOPBACK_PROBE_ROUNDS):
    """Bind an ephemeral listener on `host` and answer `rounds` sequential HTTP probes."""
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        srv.bind((host, 0))
        srv.listen(8)
        port = srv.getsockname()[1]
    except OSError:
        srv.close()
        return False
    stop = threading.Event()

    def serve():
        srv.settimeout(0.2)
        while not stop.is_set():
            try:
                conn, _ = srv.accept()
            except socket.timeout:
                continue
            except OSError:
                return
            try:
                conn.settimeout(0.5)
                conn.recv(512)
                conn.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nnemo-ok')
            except OSError:
                pass
            finally:
                conn.close()

    thread = threading.Thread(target=serve, daemon=True)
    thread.start()
    try:
        for _ in range(rounds):
            data = b''
            try:
                conn = socket.create_connection((host, port), 0.6)
                conn.settimeout(0.8)
                conn.sendall(('GET /health HTTP/1.1\r\nHost: %s\r\nConnection: close\r\n\r\n' % host).encode())
                while b'nemo-ok' not in data:
                    chunk = conn.recv(128)
                    if not chunk:
                        break
                    data += chunk
                conn.close()
            except OSError:
                return False
            if b'nemo-ok' not in data:
                return False
        return True
    finally:
        stop.set()
        srv.close()
        thread.join(1.0)


def pick_loopback_host():
    if sys.platform != 'win32':
        return '127.0.0.1'
    for host in LOOPBACK_CANDIDATES:
        if _loopback_clean(host):
            return host
    return '127.0.0.1'


def load_engine():
    metadata = json.loads((ROOT / 'vendor/UPSTREAM.json').read_text())
    path = ROOT / 'vendor/ysp-live.py'
    if hashlib.sha256(path.read_bytes()).hexdigest() != metadata['sha256']:
        raise RuntimeError('bundled device engine checksum mismatch')
    spec = importlib.util.spec_from_file_location('ysp_cast_upstream', path)
    engine = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = engine
    spec.loader.exec_module(engine)
    return engine


def configure(engine):
    pool, ledger = install(engine, None, ticket_step_wait=0)
    install_quality(engine, ledger, pool)
    # Upstream logs can contain signed URLs and device identifiers. The public Node
    # adapter reports channel/status/timing; never forward raw upstream diagnostics.
    engine.log = lambda *args, **kwargs: None
    original_init = engine.Resolver.__init__

    def resolver_init(self, args, *rest, **kwargs):
        for key, value in TICKET_TIMING.items():
            setattr(args, key, value)
        original_init(self, args, *rest, **kwargs)
    engine.Resolver.__init__ = resolver_init

    def has_ticket(resolver, slug):
        """A ticket the engine still plays from while it refreshes in the background."""
        ttl = float(getattr(getattr(resolver, 'args', None), 'stale_while_refresh_ttl', 0.0) or 0.0)
        now = engine.now_f64()
        with resolver.state_lock:
            entry = resolver.state.cache.get(slug)
            return bool(entry is not None and (entry.fresh(now) or entry.stale_usable(now, ttl))
                        and not engine.entry_missing_signed_playback_headers(entry))
    original_handler = engine.Handler
    catchup_playlist = make_catchup_playlist(engine)

    class Handler(original_handler):
        def do_GET(self, head_only=False):
            parts = urllib.parse.urlsplit(self.path)
            path = parts.path
            if path == '/health':
                return self._send(200, json.dumps({'ready': engine.resolver_ready()}),
                                  'application/json', head_only=head_only)
            if path in ('/proxy', '/proxy.ts'):
                return super().do_GET(head_only)
            if path == '/catchup.ts':
                return _serve_catchup_segment(self, parts.query, head_only)
            slug = path.removeprefix('/').removesuffix('.m3u8')
            if slug not in CHANNELS or path != '/' + slug + '.m3u8':
                return self._send(404, 'unknown channel', head_only=head_only)
            if head_only:
                return self._send(200, '', 'application/vnd.apple.mpegurl', head_only=True)
            params = urllib.parse.parse_qs(parts.query)
            if 'playbacktime' in params:
                # 回看不依赖设备票（bkliveinfo 只需引擎的 ckey 签名），直接服务
                if slug not in CATCHUP_CHANNELS:
                    return self._send(400, '该频道不支持回看', 'text/plain; charset=utf-8')
                try:
                    start = int(params.get('playbacktime', [''])[0])
                    end_raw = params.get('playbackend', [''])[0]
                    end = int(end_raw) if end_raw else start + 1800
                except (ValueError, TypeError):
                    return self._send(400, '回看时间参数无效', 'text/plain; charset=utf-8')
                try:
                    body = catchup_playlist(slug, start, end)
                except CatchupError as err:
                    return self._send(err.status, err.message, 'text/plain; charset=utf-8')
                except Exception:
                    return self._send(502, '回看取流失败，请稍后再试', 'text/plain; charset=utf-8')
                return self._send(200, body, 'application/vnd.apple.mpegurl')
            resolver = engine.resolver
            if resolver is None or not engine.resolver_ready():
                return self._send(503, 'device service preparing')
            # A failed background refresh also records a cooldown; the previous ticket keeps
            # playing meanwhile, so only a channel without one is refused here.
            if resolver.is_channel_in_cooldown(slug) and not has_ticket(resolver, slug):
                return self._send(503, 'device channel cooling down')
            started = time.time()
            try:
                playlist = resolver.fetch_channel_playlist(slug, self.headers['Host'], 'http')
                if not playlist or '#EXTM3U' not in playlist:
                    raise RuntimeError('no device playlist')
                return self._send(200, playlist, 'application/vnd.apple.mpegurl')
            except Exception:
                # Same channel-level failure bookkeeping as upstream, without starting
                # a second source. The original resolver controls recovery and tickets.
                # A failed ticket request is already counted by the engine; counting it again
                # here turned the first failure into the 60 s second-failure cooldown.
                with resolver.state_lock:
                    resolver.state.cache.pop(slug, None)
                    resolver.state.playlist_cache.pop(slug, None)
                    previous = resolver.state.channel_failures.get(slug)
                    if previous is None or previous[0] < started:
                        count = previous[2] + 1 if previous else 1
                        resolver.state.channel_failures[slug] = (time.time(), 'device request failed', count)
                return self._send(503, 'device playback unavailable; retry later or select original source')

    engine.Handler = Handler
    server_class = engine.ThreadingHTTPServer

    class Server(server_class):
        def __init__(self, address, handler):
            super().__init__(address, handler)
            engine.server_port = self.server_address[1]
            engine.server_host = self.server_address[0]
            print(json.dumps({'kind': 'listening', 'port': self.server_address[1],
                              'host': self.server_address[0]}), flush=True)

    engine.ThreadingHTTPServer = Server
    return pool


def main():
    if sys.platform == 'win32':
        install_fast_dns()
    data = Path(sys.argv[1]).resolve()
    os.umask(0o077)
    data.mkdir(parents=True, exist_ok=True)
    # stdin is a pipe held by the parent. This also handles a parent crash/SIGKILL.
    def owner_gone():
        sys.stdin.buffer.read()
        os._exit(0)
    threading.Thread(target=owner_gone, daemon=True).start()
    signal.signal(signal.SIGTERM, lambda *_: (_ for _ in ()).throw(KeyboardInterrupt()))
    engine = load_engine()
    pool = configure(engine)
    bind_host = pick_loopback_host()
    sys.argv = [str(ROOT / 'vendor/ysp-live.py'), '0', '--bind', bind_host,
                '--data-dir', str(data), '--no-engine', '--zap-debounce', '0']
    try:
        engine.main()
    finally:
        pool.close()


if __name__ == '__main__':
    main()
