#!/usr/bin/env python3
"""Минимальный CDP-клиент для проверки локализации в WebView эмулятора.

Зачем свой клиент: пакетов `websocket-client` / `ws` в системе нет, а
проверять язык по скриншотам — это OCR с ошибками. Текст из DOM точен:
видно каждую надпись так, как её видит человек.

Использование:
  cdp_eval.py <порт> "<выражение JS>"     — выполнить выражение, напечатать результат
  cdp_eval.py <порт> --locale en           — переключить язык и перезагрузить
"""
import base64
import json
import os
import socket
import sys
import time
import urllib.request


def targets(port):
    with urllib.request.urlopen(f'http://127.0.0.1:{port}/json') as r:
        return json.load(r)


class WS:
    """Ровно то, что нужно от WebSocket: текстовый кадр туда и обратно."""

    def __init__(self, url):
        assert url.startswith('ws://')
        host_port, path = url[5:].split('/', 1)
        host, port = host_port.split(':')
        self.sock = socket.create_connection((host, int(port)), timeout=20)
        key = base64.b64encode(os.urandom(16)).decode()
        req = (
            f'GET /{path} HTTP/1.1\r\nHost: {host_port}\r\nUpgrade: websocket\r\n'
            f'Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n'
            'Sec-WebSocket-Version: 13\r\n\r\n'
        )
        self.sock.sendall(req.encode())
        buf = b''
        while b'\r\n\r\n' not in buf:
            buf += self.sock.recv(4096)
        assert b'101' in buf.split(b'\r\n')[0], buf[:200]

    def send(self, text):
        data = text.encode()
        head = bytearray([0x81])
        n = len(data)
        if n < 126:
            head.append(0x80 | n)
        elif n < 65536:
            head.append(0x80 | 126)
            head += n.to_bytes(2, 'big')
        else:
            head.append(0x80 | 127)
            head += n.to_bytes(8, 'big')
        mask = os.urandom(4)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(data))
        self.sock.sendall(bytes(head) + mask + masked)

    def recv(self):
        def rd(n):
            out = b''
            while len(out) < n:
                chunk = self.sock.recv(n - len(out))
                if not chunk:
                    raise ConnectionError('закрыто')
                out += chunk
            return out

        b1, b2 = rd(2)
        ln = b2 & 0x7F
        if ln == 126:
            ln = int.from_bytes(rd(2), 'big')
        elif ln == 127:
            ln = int.from_bytes(rd(8), 'big')
        payload = rd(ln)
        return payload.decode('utf-8', 'replace')


def call(ws, method, params=None, msg_id=1):
    ws.send(json.dumps({'id': msg_id, 'method': method, 'params': params or {}}))
    while True:
        msg = json.loads(ws.recv())
        if msg.get('id') == msg_id:
            return msg


def evaluate(ws, expr):
    r = call(ws, 'Runtime.evaluate', {
        'expression': expr, 'returnByValue': True, 'awaitPromise': True,
    })
    return r.get('result', {}).get('result', {}).get('value')


def main():
    port = sys.argv[1]
    page = next(t for t in targets(port) if t.get('type') == 'page')
    ws = WS(page['webSocketDebuggerUrl'])
    call(ws, 'Runtime.enable', msg_id=1)

    if sys.argv[2] == '--locale':
        code = sys.argv[3]
        evaluate(ws, f"localStorage.setItem('vault-locale', {json.dumps(code)}); 'ok'")
        evaluate(ws, "location.reload(); 'reload'")
        time.sleep(6)
        ws = WS(next(t for t in targets(port) if t.get('type') == 'page')['webSocketDebuggerUrl'])
        call(ws, 'Runtime.enable', msg_id=1)
        print(f'язык переключён: {code}')
        print(evaluate(ws, "localStorage.getItem('vault-locale')"))
        return

    expr = sys.argv[2]
    val = evaluate(ws, expr)
    if isinstance(val, str):
        print(val)
    else:
        print(json.dumps(val, ensure_ascii=False))


if __name__ == '__main__':
    main()
