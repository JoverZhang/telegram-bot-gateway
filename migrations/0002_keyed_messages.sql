CREATE TABLE keyed_messages (
    agent TEXT NOT NULL REFERENCES agents(name),
    topic TEXT NOT NULL REFERENCES topics(id),
    key TEXT NOT NULL,
    message INTEGER NOT NULL UNIQUE REFERENCES messages(id),
    revision INTEGER NOT NULL DEFAULT 1,
    delivered INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (agent, topic, key)
);
PRAGMA user_version=2;
