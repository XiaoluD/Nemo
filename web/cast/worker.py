"""Private device-protocol worker. Original ticket/cache logic; no JCE/BK/EPG/Node fallback.

Serves the 26 channels the engine plays over the device protocol; the Node gateway decides
which of them actually come here (UHD by default, all of them when the admin opts in).

Listens on an ephemeral loopback port and exits when its owning Node process exits.
No login material is read. Device state belongs exclusively to this deployment.
"""
import datetime
import hashlib
import importlib.util
import json
import math
import os
from pathlib import Path
import re
import signal
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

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


class CatchupError(Exception):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status
        self.message = message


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
            with urllib.request.urlopen(req, timeout=8) as resp:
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
            with urllib.request.urlopen(req, timeout=10) as resp:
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
        for index in range(count):
            seq = first['seq'] + index
            ts = first['pdt'] + int(round(index * rate))
            iso = datetime.datetime.fromtimestamp(ts, tz).isoformat(timespec='seconds')
            seg = urllib.parse.urlunsplit((
                first['scheme'], first['netloc'], '%s%d.ts' % (first['prefix'], seq), first['query'], ''))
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
            print(json.dumps({'kind': 'listening', 'port': self.server_address[1]}), flush=True)

    engine.ThreadingHTTPServer = Server
    return pool


def main():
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
    sys.argv = [str(ROOT / 'vendor/ysp-live.py'), '0', '--bind', '127.0.0.1',
                '--data-dir', str(data), '--no-engine', '--zap-debounce', '0']
    try:
        engine.main()
    finally:
        pool.close()


if __name__ == '__main__':
    main()
