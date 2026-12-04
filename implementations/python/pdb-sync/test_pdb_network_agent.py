import hashlib
import hmac
import os
from datetime import datetime, timedelta, timezone

os.environ["PDB_NET_SECRET"] = "test-secret-replay"

import pdb_network_agent as na


def _nonce(agent: str, ts: str) -> str:
    msg = f"{agent}:{ts}:{na.NET_SECRET}"
    return hmac.new(na.NET_SECRET.encode(), msg.encode(), hashlib.sha256).hexdigest()[:16]


def _ts(dt: datetime) -> str:
    return dt.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def main() -> None:
    ahora = datetime.now(timezone.utc)
    ts = _ts(ahora)
    nonce = _nonce("A", ts)
    assert na.net_verify("A", nonce, ts, ahora=ahora) is True, "fresco debe valer"

    viejo = _ts(ahora - timedelta(seconds=301))
    assert na.net_verify("A", _nonce("A", viejo), viejo, ahora=ahora) is False, "replay viejo debe rechazarse"

    futuro = _ts(ahora + timedelta(seconds=31))
    assert na.net_verify("A", _nonce("A", futuro), futuro, ahora=ahora) is False, "futuro lejano debe rechazarse"

    futuro_cerca = _ts(ahora + timedelta(seconds=10))
    assert na.net_verify("A", _nonce("A", futuro_cerca), futuro_cerca, ahora=ahora) is True, "skew pequeno se acepta"

    assert na.net_verify("A", nonce, "no-es-fecha", ahora=ahora) is False
    assert na.net_verify("A", "0" * 16, ts, ahora=ahora) is False

    # Replay exacto dentro de la ventana: la caché debe rechazarlo.
    ts_r = _ts(ahora + timedelta(seconds=1))
    nonce_r = _nonce("REPLAY", ts_r)
    assert na.net_verify("REPLAY", nonce_r, ts_r, ahora=ahora) is True
    assert na.net_verify("REPLAY", nonce_r, ts_r, ahora=ahora) is False, "replay inmediato debe rechazarse"

    # Un nonce inválido no debe envenenar la caché.
    ts_c = _ts(ahora + timedelta(seconds=2))
    assert na.net_verify("CACHE", "0" * 16, ts_c, ahora=ahora) is False
    assert na.net_verify("CACHE", _nonce("CACHE", ts_c), ts_c, ahora=ahora) is True
    print("net_verify: frescura + replay cache OK")


if __name__ == "__main__":
    main()
