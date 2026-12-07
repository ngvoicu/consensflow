-- Leads step 10 (10a): who inherits. A removed coordinator's work goes to the coordinators the
-- person named: `handover` holds one row for each inheritor, `inherited` the questions whose
-- holder changed with it. It writes no row.
--
-- `lead.removal_note_id` goes: nothing ever wrote it. A removal tells each inheritor, and
-- `handover.note_id` holds those notes. Every lead's row, present or removed, stays as it is.
ALTER TABLE lead DROP COLUMN removal_note_id;

-- One row for each inheritor of a removed coordinator, all of one removal written in one write.
--   rest           1: inherits what is under no feature, and what comes late. Exactly one a removal.
--   note_id        the one note that told this inheritor; its receipt starts the inherited clocks.
--   after_id       the removal's place in the ledger's own message order (the last message id
--                  then): what the inheritor sent before it is no act of an inheritor.
--   first_read_at  the note's earliest inbox read while its paste was on its way.
CREATE TABLE handover (
  left_id INTEGER NOT NULL
    CONSTRAINT handover_left_fk REFERENCES participant (id) ON DELETE CASCADE,
  to_id INTEGER NOT NULL
    CONSTRAINT handover_to_fk REFERENCES participant (id) ON DELETE CASCADE,
  rest INTEGER NOT NULL DEFAULT 0 CONSTRAINT handover_rest_check CHECK (rest IN (0, 1)),
  note_id INTEGER CONSTRAINT handover_note_fk REFERENCES message (id) ON DELETE SET NULL,
  after_id INTEGER NOT NULL,
  first_read_at TEXT,
  PRIMARY KEY (left_id, to_id),
  CONSTRAINT handover_other_check CHECK (left_id != to_id)
) STRICT;
CREATE UNIQUE INDEX handover_rest ON handover (left_id) WHERE rest = 1;
CREATE INDEX handover_to ON handover (to_id);
CREATE UNIQUE INDEX handover_note ON handover (note_id) WHERE note_id IS NOT NULL;

CREATE TRIGGER handover_checked BEFORE INSERT ON handover
  WHEN NOT EXISTS (
    SELECT 1 FROM participant gone
    JOIN participant heir ON heir.project_id = gone.project_id
    WHERE gone.id = NEW.left_id AND heir.id = NEW.to_id
      AND gone.role IN ('chief', 'lead') AND heir.role IN ('chief', 'lead')
      AND heir.left_at IS NULL)
  BEGIN SELECT RAISE(ABORT, 'an inheritor is a coordinator still in the project'); END;
-- A note's deletion sets `note_id` to none by an update, which passes; nothing else changes.
CREATE TRIGGER handover_kept BEFORE UPDATE ON handover
  WHEN NEW.left_id IS NOT OLD.left_id OR NEW.to_id IS NOT OLD.to_id
    OR NEW.rest IS NOT OLD.rest OR NEW.after_id IS NOT OLD.after_id
    OR (OLD.note_id IS NOT NULL AND NEW.note_id IS NOT NULL AND NEW.note_id IS NOT OLD.note_id)
    OR (OLD.first_read_at IS NOT NULL AND NEW.first_read_at IS NOT OLD.first_read_at)
  BEGIN SELECT RAISE(ABORT, 'a handover is kept as it happened'); END;
-- Its row goes only with one of its two participants, which go only with their project.
CREATE TRIGGER handover_stays BEFORE DELETE ON handover
  WHEN EXISTS (SELECT 1 FROM participant WHERE id = OLD.left_id)
    AND EXISTS (SELECT 1 FROM participant WHERE id = OLD.to_id)
  BEGIN SELECT RAISE(ABORT, 'a handover is kept as it happened'); END;

-- A question whose holder changed at a removal: the one asked (a member's question, answered by
-- its holder) or the asker (a coordinator's pause with words, whose answer comes to its holder).
-- The question's own row, its recipient, its sender and its receipt stay as they were. One row a
-- hop: hop 1 leaves a party of the question, each later hop leaves the inheritor of the hop before.
CREATE TABLE inherited (
  question_id INTEGER NOT NULL
    CONSTRAINT inherited_question_fk REFERENCES message (id) ON DELETE CASCADE,
  hop INTEGER NOT NULL CONSTRAINT inherited_hop_check CHECK (hop >= 1),
  left_id INTEGER NOT NULL,
  to_id INTEGER NOT NULL,
  PRIMARY KEY (question_id, hop),
  CONSTRAINT inherited_handover_fk FOREIGN KEY (left_id, to_id)
    REFERENCES handover (left_id, to_id) ON DELETE CASCADE
) STRICT;
CREATE UNIQUE INDEX inherited_from ON inherited (question_id, left_id);
CREATE INDEX inherited_to ON inherited (to_id, question_id);
CREATE INDEX inherited_handover ON inherited (left_id, to_id);

CREATE TRIGGER inherited_checked BEFORE INSERT ON inherited
  WHEN NOT EXISTS (
    SELECT 1 FROM message q
    JOIN participant gone ON gone.id = NEW.left_id AND gone.project_id = q.project_id
    WHERE q.id = NEW.question_id AND q.kind = 'question'
      AND NEW.hop = 1 + (SELECT COALESCE(MAX(hop), 0) FROM inherited
                         WHERE question_id = NEW.question_id)
      AND CASE WHEN NEW.hop = 1 THEN NEW.left_id IN (q.sender_id, q.recipient_id)
               ELSE NEW.left_id = (SELECT to_id FROM inherited
                                   WHERE question_id = NEW.question_id AND hop = NEW.hop - 1)
          END)
  BEGIN SELECT RAISE(ABORT, 'a question is inherited from who holds it'); END;
CREATE TRIGGER inherited_kept BEFORE UPDATE ON inherited
  BEGIN SELECT RAISE(ABORT, 'an inherited question is kept as it happened'); END;
CREATE TRIGGER inherited_stays BEFORE DELETE ON inherited
  WHEN EXISTS (SELECT 1 FROM message WHERE id = OLD.question_id)
    AND EXISTS (SELECT 1 FROM handover WHERE left_id = OLD.left_id AND to_id = OLD.to_id)
  BEGIN SELECT RAISE(ABORT, 'an inherited question is kept as it happened'); END;
