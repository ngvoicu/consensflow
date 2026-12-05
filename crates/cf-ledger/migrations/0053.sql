-- A failed check's messages hold its words at the person's gate independently.
CREATE TABLE feature_check_delivery (
  check_id INTEGER NOT NULL REFERENCES feature_check(id) ON DELETE CASCADE,
  message_id INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
  PRIMARY KEY (check_id, message_id)
) STRICT;
CREATE INDEX feature_check_delivery_message ON feature_check_delivery (message_id);
