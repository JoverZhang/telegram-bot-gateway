"""Local Telegram responses, captured requests and controllable delivery faults."""

import collections
import http.server
import json
import threading
import time


class Telegram(http.server.BaseHTTPRequestHandler):
    lock = threading.Lock()
    updates = []
    calls = []
    sends = []
    reactions = []
    faults = collections.deque()
    mid = 100
    tid = 10
    held = threading.Event()
    resume = threading.Event()

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        method = self.path.rsplit("/", 1)[-1]
        with self.lock:
            self.calls.append((method, body))
            result = True
            status = 200
            envelope = None
            if method == "getMe":
                result = {"id": 999, "is_bot": True, "username": "gateway_test_bot"}
            elif method == "getUpdates":
                Telegram.updates = [
                    u for u in self.updates if u["update_id"] >= body.get("offset", 0)
                ]
                result = list(Telegram.updates)
            elif method == "getWebhookInfo":
                result = {"url": ""}
            elif method == "getChat":
                result = {
                    "id": body["chat_id"],
                    "title": "Test group",
                    "type": "supergroup",
                    "is_forum": True,
                }
            elif method == "getChatMember":
                result = {"status": "administrator", "can_manage_topics": True}
            elif method == "createForumTopic":
                Telegram.tid += 1
                result = {"message_thread_id": self.tid, "name": body["name"]}
                if getattr(Telegram, "lose_create_response", False):
                    self.close_connection = True
                    return
            elif method == "sendMessage":
                mode = self.faults.popleft() if self.faults else None
                if mode == "retry":
                    status = 429
                    envelope = {
                        "ok": False,
                        "error_code": 429,
                        "parameters": {"retry_after": 1},
                        "description": "rate limited",
                    }
                elif mode == "blocked":
                    status = 403
                    envelope = {
                        "ok": False,
                        "error_code": 403,
                        "description": "forbidden",
                    }
                if envelope is None:
                    Telegram.mid += 1
                    self.sends.append(body)
                    result = {
                        "message_id": self.mid,
                        "date": int(time.time()),
                        "chat": {"id": body["chat_id"]},
                    }
                    if mode == "hold":
                        self.held.set()
                        assert self.resume.wait(8)
                    if mode == "lost":
                        self.close_connection = True
                        return
            elif method == "setMessageReaction":
                if getattr(Telegram, "reject_reactions", False):
                    status = 403
                    envelope = {
                        "ok": False,
                        "error_code": 403,
                        "description": "reactions disabled",
                    }
                else:
                    self.reactions.append(body)
            data = json.dumps(envelope or {"ok": True, "result": result}).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass
