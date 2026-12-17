"""A stable key must update a single Telegram message, even across restarts."""


def run(api, cli, topic, telegram, eventually, stop, start):
    cmd = ("--agent", "alpha", "message", "put", topic, "--key", "build.current")

    def listing():
        return api("message/list", agent="alpha", topic=topic)["bindings"]

    cli(*cmd[:-1], "bad/key", "building", ok=False)
    cli(*cmd, " ", ok=False)
    cli(*cmd, "😀" * 2049, ok=False)
    assert not listing()

    first = cli(*cmd, "building", "--silent")
    eventually(lambda: listing()[0]["status"] == "done")
    assert telegram.sends[-1]["disable_notification"] is True
    platform_id = telegram.mid
    stop()
    start()
    assert cli(*cmd, "done") == first
    eventually(lambda: listing()[0]["status"] == "done")
    assert cli(*cmd, "done") == first
    assert cli("--agent", "alpha", "message", "list", topic)["bindings"] == listing()
    assert listing()[0]["revision"] == 2
    assert api("message/list", agent="beta", topic=topic)["bindings"] == []
    assert api("history", agent="beta", topic=topic)["messages"][0]["content"] == "done"
    edits = [b for m, b in telegram.calls if m == "editMessageText"]
    assert len(edits) == 1 and edits[0]["message_id"] == platform_id
    assert edits[0]["text"] == "done"
    assert telegram.mid == platform_id
    with telegram.lock:
        telegram.faults.append("hold")
    other = (*cmd[:-1], "build.next")
    initial = cli(*other, "old")
    assert telegram.held.wait(5)
    try:
        assert cli(*other, "middle") == initial
        assert cli(*other, "final") == initial
    finally:
        telegram.resume.set()
    eventually(lambda: listing()[-1]["delivered"] == 3)
    edits = [b for m, b in telegram.calls if m == "editMessageText"]
    assert edits[-1]["text"] == "final" and len(edits) == 2

    with telegram.lock:
        telegram.faults.append("lost")
    lost = (*cmd[:-1], "build.retry")
    cli(*lost, "ambiguous")
    eventually(lambda: listing()[-1]["status"] == "uncertain")
    stop()
    start()
    cli(*lost, "ambiguous")
    assert listing()[-1]["status"] == "uncertain"
    assert sum(item["text"] == "ambiguous" for item in telegram.sends) == 1
    return [
        "silent keyed send, edit across restart and no-op replay",
        "latest edit wins in flight, unknown initial send stays paused",
    ]
