"""Exercise startup with synthetic databases before the fresh-install scenarios."""

from contextlib import closing
import sqlite3
import subprocess


def run(root, data, env, telegram, start, stop, cli):
    data.mkdir()
    path = data / "gateway.sqlite"

    # A newer database must remain byte-for-byte unchanged, including its journal mode.
    with closing(sqlite3.connect(path)) as db:
        db.executescript("""
            PRAGMA journal_mode=DELETE;
            CREATE TABLE example(value TEXT);
            INSERT INTO example VALUES ('keep');
            PRAGMA user_version=3;
        """)
    original = path.read_bytes()
    refused = subprocess.run(
        [root / "target/debug/tbg-gateway"],
        env=env,
        capture_output=True,
        text=True,
        timeout=5,
    )
    assert refused.returncode != 0 and "database schema is newer" in refused.stderr
    assert path.read_bytes() == original
    assert not list(data.glob("gateway.sqlite-*"))
    assert not telegram.calls
    data.rename(data.with_name("unsupported"))

    data.mkdir()
    with closing(sqlite3.connect(path)) as db:
        db.executescript((root / "migrations/0001_initial.sql").read_text())
        db.executescript("""
            INSERT INTO agents VALUES ('reader', 0);
            INSERT INTO groups VALUES (-200, 'Example', 1, 1);
            INSERT INTO topics VALUES ('t200_7', -200, 7, 'Updates', 'reader', 0);
            INSERT INTO messages VALUES (42, 't200_7', NULL, 123, 'Before upgrade', 0, NULL);
            INSERT INTO subscriptions VALUES ('reader', 't200_7', 1, 0, 42);
        """)
    start()
    try:
        reader = ("--agent", "reader")
        history = cli(*reader, "history", "t200_7")["messages"]
        assert [(m["msg_id"], m["content"]) for m in history] == [("m42", "Before upgrade")]
        assert cli(*reader, "subscriptions")["subscriptions"] == [
            {"topic": "t200_7", "last_acked_msg_id": "m42", "muted": False}
        ]
        assert cli(*reader, "message", "list", "t200_7") == {"bindings": []}
    finally:
        stop()
    with closing(sqlite3.connect(path)) as db:
        assert db.execute("PRAGMA user_version").fetchone() == (2,)
        assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
    data.rename(data.with_name("upgraded"))
    return [
        "newer schemas refused before database changes or Telegram calls",
        "v1 upgrade preserves history and acknowledgements and enables editable messages",
    ]
