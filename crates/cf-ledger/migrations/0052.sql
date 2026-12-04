-- A held landing retains the exact proposal shown to the person.
CREATE TABLE landing_proposal (
  message_id INTEGER PRIMARY KEY REFERENCES message(id) ON DELETE CASCADE,
  owner TEXT NOT NULL,
  head TEXT NOT NULL,
  target TEXT NOT NULL,
  branch TEXT NOT NULL
);

-- A landing's identity survives a stop and cannot be overwritten by another look.
CREATE TABLE landing_attempt (
  id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
  copy_id INTEGER NOT NULL REFERENCES copy(id) ON DELETE CASCADE,
  message_id INTEGER REFERENCES message(id) ON DELETE SET NULL,
  owner TEXT NOT NULL,
  head TEXT NOT NULL,
  target TEXT NOT NULL,
  branch TEXT NOT NULL
);
