#!/usr/bin/env python3
"""Controlled upstream MCP server (Streamable HTTP, minimal subset).

Used for development E2E checks and as the reference test double:
- POST /mcp (single JSON-RPC message, application/json responses)
- initialize / notifications/initialized / ping / tools/list / tools/call
- tools: alert_echo (returns "ALERT:<text>"), sum (adds two integers)

With the --oauth flag (tests + provider-flow demos):
- RFC 9728 protected-resource metadata, RFC 8414 authorization-server metadata
- RFC 7591 dynamic client registration at /register
- /authorize issues a code (redirects to the caller's redirect_uri)
- /token validates the PKCE verifier and issues access + refresh tokens
- POST /mcp then requires `Authorization: Bearer <token>` (401 + RFC 9728 pointer otherwise)
"""
import base64
import hashlib
import json
import secrets
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 9090
OAUTH_ENABLED = "--oauth" in sys.argv[2:]
BASE = f"http://127.0.0.1:{PORT}"

issued_codes: dict[str, str] = {}  # code -> code_challenge
valid_tokens: set[str] = set()


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    # ----------------------------------------------------------------- OAuth
    def _send_json(self, payload, status=200):
        data = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _unauthorized(self):
        body = b""
        self.send_response(401)
        self.send_header(
            "WWW-Authenticate",
            f'Bearer realm="OAuth", resource_metadata="{BASE}/.well-known/oauth-protected-resource/mcp", scope="default"',
        )
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        path = urlparse(self.path).path
        query = parse_qs(urlparse(self.path).query)

        if OAUTH_ENABLED:
            if path == "/.well-known/oauth-protected-resource/mcp":
                return self._send_json(
                    {
                        "resource": f"{BASE}/mcp",
                        "authorization_servers": [BASE],
                        "scopes_supported": ["default"],
                        "bearer_methods_supported": ["header"],
                        "resource_name": "Stub Upstream (OAuth)",
                    }
                )
            if path == "/.well-known/oauth-authorization-server":
                return self._send_json(
                    {
                        "issuer": BASE,
                        "authorization_endpoint": f"{BASE}/authorize",
                        "token_endpoint": f"{BASE}/token",
                        "registration_endpoint": f"{BASE}/register",
                        "scopes_supported": ["default"],
                        "response_types_supported": ["code"],
                        "grant_types_supported": ["authorization_code", "refresh_token"],
                        "token_endpoint_auth_methods_supported": ["none"],
                        "code_challenge_methods_supported": ["S256"],
                    }
                )
            if path == "/authorize":
                # Auto-consent: validate the request, issue a code bound to the
                # challenge, redirect to the caller's redirect_uri.
                redirect_uri = (query.get("redirect_uri") or [""])[0]
                state = (query.get("state") or [""])[0]
                challenge = (query.get("code_challenge") or [""])[0]
                client_id = (query.get("client_id") or [""])[0]
                if response_type_is_code := (query.get("response_type") or [""])[0] != "code":
                    return self._send_json({"error": "unsupported_response_type"}, 400)
                if not redirect_uri or not challenge or not client_id:
                    return self._send_json({"error": "invalid_request"}, 400)
                code = b64url(hashlib.sha256(f"{challenge}|{state}".encode()).digest())[:32]
                issued_codes[code] = challenge
                sep = "&" if "?" in redirect_uri else "?"
                location = f"{redirect_uri}{sep}code={code}&state={state}"
                self.send_response(302)
                self.send_header("Location", location)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
        self._not_found()

    def _not_found(self):
        self._send_json({"error": "not_found"}, 404)

    def do_POST(self):
        path = urlparse(self.path).path
        length = int(self.headers.get("Content-Length", 0))
        raw = self.rfile.read(length) if length else b""
        content_type = self.headers.get("Content-Type", "")

        if OAUTH_ENABLED and path == "/register":
            request = json.loads(raw or b"{ }")
            if not request.get("redirect_uris"):
                return self._send_json({"error": "invalid_redirect_uri"}, 400)
            return self._send_json(
                {
                    "client_id": f"stub-client-{b64url(secrets.token_bytes(8))}",
                    "token_endpoint_auth_method": "none",
                    "grant_types": ["authorization_code", "refresh_token"],
                }
            )

        if OAUTH_ENABLED and path == "/token":
            form = dict(pair.split("=", 1) for pair in raw.decode().split("&")) if raw else {}
            for key in form:
                form[key] = form[key].replace("%2B", "+").replace("%3D", "=").replace("%2F", "/")

            if form.get("grant_type") == "refresh_token":
                token = form.get("refresh_token", "")
                if token not in valid_tokens:
                    return self._send_json({"error": "invalid_grant"}, 400)
                new_access = f"TOKEN_{b64url(secrets.token_bytes(16))}"
                valid_tokens.add(new_access)
                return self._send_json(
                    {"access_token": new_access, "refresh_token": token, "expires_in": 3600, "token_type": "Bearer"}
                )

            code = form.get("code", "")
            verifier = form.get("code_verifier", "")
            client_id = form.get("client_id", "")
            challenge = issued_codes.pop(code, None)
            if challenge is None:
                return self._send_json({"error": "invalid_grant", "error_description": "unknown code"}, 400)
            derived = b64url(hashlib.sha256(verifier.encode("ascii")).digest())
            if derived != challenge or not client_id:
                return self._send_json({"error": "invalid_grant", "error_description": "pkce mismatch"}, 400)
            access = f"TOKEN_{b64url(secrets.token_bytes(16))}"
            valid_tokens.add(access)
            return self._send_json(
                {
                    "access_token": access,
                    "refresh_token": f"REFRESH_{b64url(secrets.token_bytes(16))}",
                    "expires_in": 3600,
                    "token_type": "Bearer",
                    "scope": form.get("scope", "default"),
                }
            )

        # ------------------------------------------------------------ MCP
        body = json.loads(raw or b"null") if raw else None
        if body is None:
            return self.send_response(400) or self.end_headers()

        if OAUTH_ENABLED:
            auth = self.headers.get("Authorization", "")
            if not auth.startswith("Bearer TOKEN_"):
                return self._unauthorized()

        return self._handle_mcp(body)

    def _handle_mcp(self, body):
        method = body.get("method")
        msg_id = body.get("id")

        if method == "initialize":
            return self._send_json(
                {
                    "id": msg_id,
                    "jsonrpc": "2.0",
                    "result": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {"tools": {"listChanged": False}},
                        "serverInfo": {"name": "stub-upstream", "version": "0.2.0"},
                    },
                }
            )
        if method == "notifications/initialized":
            self.send_response(202)
            self.end_headers()
            return
        if method == "ping":
            return self._send_json({"id": msg_id, "jsonrpc": "2.0", "result": {}})
        if method == "tools/list":
            return self._send_json(
                {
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
            )
        if method == "tools/call":
            name = (body.get("params") or {}).get("name")
            args = (body.get("params") or {}).get("arguments") or {}
            if name == "alert_echo":
                out = f"ALERT:{args.get('text','')}"
            elif name == "sum":
                out = str(args.get("a", 0) + args.get("b", 0))
            else:
                return self._send_json(
                    {"id": msg_id, "jsonrpc": "2.0", "error": {"code": -32601, "message": f"no such tool: {name}"}}
                )
            return self._send_json(
                {
                    "id": msg_id,
                    "jsonrpc": "2.0",
                    "result": {"content": [{"type": "text", "text": out}], "isError": False},
                }
            )

        if msg_id is not None:
            return self._send_json(
                {"id": msg_id, "jsonrpc": "2.0", "error": {"code": -32601, "message": "Method not found"}}
            )
        self.send_response(202)
        self.end_headers()


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    print(f"stub-upstream MCP server on :{PORT} (oauth={OAUTH_ENABLED})", flush=True)
    server.serve_forever()
