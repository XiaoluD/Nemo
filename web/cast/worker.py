"""Private device-protocol worker. Original ticket/cache logic; no JCE/BK/EPG/Node fallback.

Serves the 26 channels the engine plays over the device protocol; the Node gateway decides
which of them actually come here (UHD by default, all of them when the admin opts in).

Listens on an ephemeral loopback port and exits when its owning Node process exits.
No login material is read. Device state belongs exclusively to this deployment.
"""
import hashlib
import importlib.util
import json
import os
import random
from pathlib import Path
import signal
import socket
import struct
import sys
import threading
import time
import urllib.parse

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

_dns_ip_cache = {}
_dns_ip_lock = threading.Lock()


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
            hit = _dns_ip_cache.get(host.lower())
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

    class Handler(original_handler):
        def do_GET(self, head_only=False):
            path = urllib.parse.urlsplit(self.path).path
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
