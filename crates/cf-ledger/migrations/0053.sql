-- A failed check's messages hold its words at the person's gate independently.
CREATE TABLE feature_check_delivery (
  check_id INTEGER NOT NULL REFERENCES feature_check(id) ON DELETE CASCADE,
  message_id INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
  PRIMARY KEY (check_id, message_id)
) STRICT;
CREATE INDEX feature_check_delivery_message ON feature_check_delivery (message_id);

-- Earlier builds wrote the same failed-check words before delivery links existed.
INSERT OR IGNORE INTO feature_check_delivery (check_id, message_id)
SELECT c.id, m.id
FROM feature_check c
JOIN task t ON t.id = c.feature_id
JOIN message m ON m.task_id = c.feature_id AND m.sender_id = c.recorded_by_id
  AND m.kind IN ('task', 'note')
  AND m.body = 'Check of T-' || t.number || ' at ' || c.head || ' failed: ' || c.words
WHERE c.result = 'failed';
