#!/usr/bin/env python3
"""Controlled upstream MCP server (Streamable HTTP, minimal subset).

Used for development E2E checks and as the reference test double:
- POST /mcp (single JSON-RPC message, application/json responses)
- initialize / notifications/initialized / ping / tools/list / tools/call
- tools: alert_echo (returns "ALERT:<text>"), sum (adds two integers)
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 9090


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(length) or b"null") if length else None
        if body is None:
            self.send_response(400)
            self.end_headers()
            return

        method = body.get("method")
        msg_id = body.get("id")
        response = None

        if method == "initialize":
            response = {
                "id": msg_id,
                "jsonrpc": "2.0",
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {"listChanged": False}},
                    "serverInfo": {"name": "stub-upstream", "version": "0.2.0"},
                },
            }
        elif method == "notifications/initialized":
            self.send_response(202)
            self.end_headers()
            return
        elif method == "ping":
            response = {"id": msg_id, "jsonrpc": "2.0", "result": {}}
        elif method == "tools/list":
            response = {
                "id": msg_id,
                "jsonrpc": "2.0",
                "result": {
                    "tools": [
                        {
                            "name": "alert_echo",
                            "title": "Alert Echo",
                            "description": "Returns ALERT: followed by the input text.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {"text": {"type": "string"}},
                                "required": ["text"],
                            },
                        },
                        {
                            "name": "sum",
                            "description": "Adds two numbers.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {"a": {"type": "number"}, "b": {"type": "number"}},
                                "required": ["a", "b"],
                            },
                        },
                    ]
                },
            }
        elif method == "tools/call":
            name = (body.get("params") or {}).get("name")
            args = (body.get("params") or {}).get("arguments") or {}
            if name == "alert_echo":
                out = f"ALERT:{args.get('text', '')}"
            elif name == "sum":
                out = str(args.get("a", 0) + args.get("b", 0))
            else:
                response = {
                    "id": msg_id,
                    "jsonrpc": "2.0",
                    "error": {"code": -32601, "message": f"no such tool: {name}"},
                }
                self._send_json(response)
                return
            response = {
                "id": msg_id,
                "jsonrpc": "2.0",
                "result": {
                    "content": [{"type": "text", "text": out}],
                    "isError": False,
                },
            }
        else:
            if msg_id is not None:
                self._send_json(
                    {"id": msg_id, "jsonrpc": "2.0",
                     "error": {"code": -32601, "message": "Method not found"}}
                )
            else:
                self.send_response(202)
                self.end_headers()
            return

        self._send_json(response)

    def _send_json(self, payload):
        data = json.dumps(payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    print(f"stub-upstream MCP server on :{PORT}", flush=True)
    server.serve_forever()
