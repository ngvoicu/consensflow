-- A held landing retains the exact proposal shown to the person.
CREATE TABLE landing_proposal (
  message_id INTEGER PRIMARY KEY REFERENCES message(id) ON DELETE CASCADE,
  owner TEXT NOT NULL,
  head TEXT NOT NULL,
  target TEXT NOT NULL,
  branch TEXT NOT NULL
);
