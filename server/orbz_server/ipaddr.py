"""IPv4 / IPv6 helpers: which address a listener binds, and which key an address is rate-limited under."""
import ipaddress
import socket


def net_key(ip):
    """The key rate limits and counters use for a client address.

    One IPv6 customer normally holds a whole /64 (billions of addresses), so counting single IPv6 addresses would let
    anyone dodge a limit by changing the last 64 bits. IPv6 addresses therefore count as their /64; IPv4 addresses (and
    IPv4-mapped IPv6 ones) as themselves. Anything that is not an address (an account name, say) is returned unchanged.
    """
    if not isinstance(ip, str) or (":" not in ip and not ip.replace(".", "").isdigit()):
        return ip
    try:
        a = ipaddress.ip_address(ip.split("%", 1)[0])
    except ValueError:
        return ip
    if a.version == 4:
        return str(a)
    if a.ipv4_mapped is not None:
        return str(a.ipv4_mapped)
    return str(ipaddress.ip_network((int(a) >> 64 << 64, 64)))


def dual_stack_available():
    """True when a socket can listen on IPv6 and IPv4 at once on this machine (and inside this container)."""
    if not socket.has_ipv6:
        return False
    try:
        s = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
    except OSError:
        return False
    try:
        s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0)
        s.bind(("::", 0))
        return True
    except OSError:
        return False
    finally:
        s.close()


def listen_host(host):
    """`auto` -> `::` (IPv6 and IPv4 together) where that works, else `0.0.0.0`; everything else as written."""
    if host in ("", "auto"):
        return "::" if dual_stack_available() else "0.0.0.0"
    return host


def url_host(host):
    """A host for use in a URL: IPv6 literals need brackets."""
    return "[%s]" % host if ":" in host and not host.startswith("[") else host
