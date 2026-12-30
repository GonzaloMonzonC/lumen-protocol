#!/usr/bin/env python3
"""Suite de regresión del ecosistema (no romper).
Determinista: health + exec + rutinas clave del MVM. Exit 0 = todo OK.
Los LLM externos (deepseek/Tom) NO se prueban aquí (no deterministas).
"""
import json, subprocess, sys, urllib.request, os, time, hmac, hashlib

FAILS = []

# DDP_HMAC_KEY: el servidor poli exige firma HMAC en /v1/exec cuando está configurada.
_HMAC_KEY = (os.environ.get("DDP_HMAC_KEY") or "").strip()
if not _HMAC_KEY:
    # Fallback: leer ~/.hermes/secrets.env (mismo patrón que los scripts de cron)
    try:
        _sec = os.path.join(os.path.expanduser("~"), ".hermes", "secrets.env")
        if os.path.exists(_sec):
            for _ln in open(_sec, encoding="utf-8"):
                _ln = _ln.strip()
                if _ln.startswith("DDP_HMAC_KEY="):
                    _HMAC_KEY = _ln.split("=", 1)[1].strip().strip('"').strip("'")
                    break
    except Exception:
        pass

def _http(url, timeout=10):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        body = json.loads(r.read())
    return body

def _exec(code, gas=30000, timeout=40):
    body = json.dumps({'code': code, 'gas_limit': gas})
    headers = {"Content-Type": "application/json"}
    if _HMAC_KEY:
        ts = str(int(time.time()))
        msg = ts + body + _HMAC_KEY
        sig = hmac.new(_HMAC_KEY.encode(), msg.encode(), hashlib.sha256).hexdigest()
        headers["X-DDP-Timestamp"] = ts
        headers["X-DDP-HMAC"] = sig
    req = urllib.request.Request("http://127.0.0.1:8082/v1/exec",
        data=body.encode(), headers=headers, method="POST")
    with urllib.request.urlopen(req, timeout=timeout) as r:
        d = json.loads(r.read().decode())
    if not d.get('ok'):
        raise RuntimeError(d.get('error') or 'exec no ok')
    return (d.get('output') or '').strip()

def check(name, fn):
    # F3: las lambdas devuelven bool; antes el resultado se descartaba y la
    # suite solo fallaba con excepcion -> VERDE falso aunque una rutina no existiera.
    try:
        if fn() is False:
            raise AssertionError('condición falsa')
        print(f'[PASS] {name}')
        return True
    except Exception as e:
        print(f'[FAIL] {name}: {e}')
        FAILS.append(name)
        return False

ok = True
ok &= check('vm-api :8081 health', lambda: _http('http://127.0.0.1:8081/health'))
ok &= check('poli :8082 health', lambda: _http('http://127.0.0.1:8082/health'))
ok &= check('exec trivial', lambda: _exec('W "ping"') == 'ping')
# F3: una rutina sembrada puede devolver $D=10 (valor + descendientes), no 1.
# Semántica correcta (misma que mvm_smoke.py): existe si $D != 0.
ok &= check('rutina FIXER sembrada', lambda: _exec('W $D(^ROUTINE("FIXER"))') != '0')
ok &= check('rutina LLMFREE sembrada', lambda: _exec('W $D(^ROUTINE("LLMFREE"))') != '0')
ok &= check('rutina LLMROUTER sembrada', lambda: _exec('W $D(^ROUTINE("LLMROUTER"))') != '0')
ok &= check('KANBANCNT responde', lambda: _exec('W $$CNT^KANBANCNT()') != '')
ok &= check('FIXLOG escribible', lambda: _exec('S ^FIXLOG($H,"suite")="1" W $G(^FIXLOG($H,"suite"))') == '1')

print(f'\nRESULTADO: {"SUITE VERDE" if not FAILS else f"SUITE ROJA: {FAILS}"}')
sys.exit(0 if not FAILS else 1)
