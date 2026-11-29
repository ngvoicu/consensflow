-- The copy's rows and the feature's (leads step 16): D1a's C04a with `into_copy_id`, and the
-- rows of a feature, its landings and its checks. It writes no row, and nothing a person or a
-- window can do makes one yet.

-- Whether the project's tasks of a writing role take a copy each, and the paths freed in a
-- cancelled task's copy. Set by nothing yet.
ALTER TABLE project ADD COLUMN copies INTEGER NOT NULL DEFAULT 0
  CONSTRAINT project_copies_check CHECK (copies IN (0, 1));
ALTER TABLE project ADD COLUMN build_folders TEXT NOT NULL DEFAULT '[]';

-- A line of work's folder and branch. A copy names the task it was made for by number, so it
-- outlives that task's row; no copy is deleted but with its project.
CREATE TABLE copy (
  id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL CONSTRAINT copy_project_fk REFERENCES project (id) ON DELETE CASCADE,
  task_number INTEGER NOT NULL,
  -- The copy whose branch it starts from, and the one whose branch an accept brings it into;
  -- none: the branch checked out in the project's folder.
  from_copy_id INTEGER CONSTRAINT copy_from_fk REFERENCES copy (id),
  into_copy_id INTEGER CONSTRAINT copy_into_fk REFERENCES copy (id),
  -- A commit or a branch; none: the commit the project has checked out.
  start_from TEXT,
  brings_in INTEGER NOT NULL DEFAULT 1 CONSTRAINT copy_brings_in_check CHECK (brings_in IN (0, 1)),
  -- Written once, before git is asked.
  folder TEXT,
  branch TEXT,
  base TEXT,
  named_at TEXT,
  made_at TEXT,
  -- What the making that stands carried in, each file with its hash: what a Remove compares.
  carried TEXT NOT NULL DEFAULT '[]',
  -- Every path any making carried in: a branch keeps what an earlier one put there.
  carried_ever TEXT NOT NULL DEFAULT '[]',
  busy TEXT CONSTRAINT copy_busy_check CHECK (busy IN ('accept', 'remove', 'land')),
  busy_task INTEGER,
  busy_result INTEGER,
  busy_by TEXT,
  busy_since TEXT,
  free_build INTEGER NOT NULL DEFAULT 0,
  removed_at TEXT,
  created_at TEXT NOT NULL
) STRICT;

-- The folder a window works in; none: the project's.
ALTER TABLE participant ADD COLUMN copy_id INTEGER
  CONSTRAINT participant_copy_fk REFERENCES copy (id);
-- The copy whose work the task's accept brings in; none where there is nothing to bring.
ALTER TABLE task ADD COLUMN copy_id INTEGER CONSTRAINT task_copy_fk REFERENCES copy (id);
ALTER TABLE task ADD COLUMN here INTEGER NOT NULL DEFAULT 0
  CONSTRAINT task_here_check CHECK (here IN (0, 1));
-- What an accept brought, written by it.
ALTER TABLE task ADD COLUMN brought_head TEXT;
ALTER TABLE task ADD COLUMN brought_into TEXT;
ALTER TABLE task ADD COLUMN brought_at TEXT;
-- The task whose copy it works in (`cf task add --of T-12`).
ALTER TABLE task ADD COLUMN of_task INTEGER
  CONSTRAINT task_of_fk REFERENCES task (id) ON DELETE SET NULL;
-- The feature it is under.
ALTER TABLE task ADD COLUMN feature_id INTEGER
  CONSTRAINT task_feature_fk REFERENCES task (id) ON DELETE SET NULL;

CREATE TRIGGER participant_copy_fixed BEFORE UPDATE OF copy_id ON participant
  WHEN NEW.copy_id IS NOT OLD.copy_id
  BEGIN SELECT RAISE(ABORT, 'a session never changes folder'); END;
CREATE TRIGGER copy_named_once BEFORE UPDATE OF folder, branch, base, named_at ON copy
  WHEN OLD.named_at IS NOT NULL
   AND (NEW.folder IS NOT OLD.folder OR NEW.branch IS NOT OLD.branch OR NEW.base IS NOT OLD.base
        OR NEW.named_at IS NOT OLD.named_at)
  BEGIN SELECT RAISE(ABORT, 'a copy keeps its folder, its branch and its base'); END;
CREATE TRIGGER copy_target_fixed BEFORE UPDATE OF into_copy_id ON copy
  WHEN NEW.into_copy_id IS NOT OLD.into_copy_id
  BEGIN SELECT RAISE(ABORT, 'a copy keeps where it is brought into'); END;
CREATE TRIGGER copy_source_fixed BEFORE UPDATE OF from_copy_id, start_from ON copy
  WHEN NEW.from_copy_id IS NOT OLD.from_copy_id OR NEW.start_from IS NOT OLD.start_from
  BEGIN SELECT RAISE(ABORT, 'a copy keeps where it starts from'); END;
CREATE TRIGGER copy_carried_kept BEFORE UPDATE OF carried_ever ON copy
  WHEN EXISTS (SELECT 1 FROM json_each(OLD.carried_ever) AS had
    WHERE had.value NOT IN (SELECT value FROM json_each(NEW.carried_ever)))
  BEGIN SELECT RAISE(ABORT, 'a copy keeps every path it was given'); END;
-- A REPLACE takes the old row away with no delete trigger run: an id that is there is refused
-- before the conflict is. A row that asks for no id has none here.
CREATE TRIGGER copy_written_once BEFORE INSERT ON copy
  WHEN EXISTS (SELECT 1 FROM copy WHERE id = NEW.id)
  BEGIN SELECT RAISE(ABORT, 'a copy is written once'); END;

-- A feature is a task assigned to its owner, with this row beside it.
CREATE TABLE feature (
  task_id INTEGER PRIMARY KEY CONSTRAINT feature_task_fk REFERENCES task (id) ON DELETE CASCADE,
  copy_id INTEGER CONSTRAINT feature_copy_fk REFERENCES copy (id),
  -- Why it has no copy, as it was read, where the project can have none.
  no_copy_because TEXT,
  -- The owner's last look at what a landing would bring.
  looked_head TEXT,
  looked_target TEXT,
  looked_branch TEXT,
  looked_at TEXT
) STRICT;

CREATE TABLE feature_landing (
  id INTEGER PRIMARY KEY,
  feature_id INTEGER NOT NULL
    CONSTRAINT feature_landing_feature_fk REFERENCES task (id) ON DELETE CASCADE,
  head TEXT NOT NULL,
  branch TEXT NOT NULL,
  target_was TEXT NOT NULL,
  by_id INTEGER NOT NULL CONSTRAINT feature_landing_by_fk REFERENCES participant (id),
  at TEXT NOT NULL
) STRICT;

CREATE TABLE feature_check (
  id INTEGER PRIMARY KEY,
  feature_id INTEGER NOT NULL
    CONSTRAINT feature_check_feature_fk REFERENCES task (id) ON DELETE CASCADE,
  head TEXT NOT NULL,
  result TEXT NOT NULL CONSTRAINT feature_check_result_check CHECK (result IN ('passed', 'failed')),
  by_id INTEGER NOT NULL CONSTRAINT feature_check_by_fk REFERENCES participant (id),
  evidence_task_id INTEGER
    CONSTRAINT feature_check_evidence_fk REFERENCES task (id) ON DELETE SET NULL,
  words TEXT NOT NULL,
  recorded_by_id INTEGER NOT NULL CONSTRAINT feature_check_recorded_fk REFERENCES participant (id),
  at TEXT NOT NULL
) STRICT;

CREATE TRIGGER feature_landing_kept BEFORE UPDATE ON feature_landing
  BEGIN SELECT RAISE(ABORT, 'a landing is kept as it happened'); END;
-- One change is let through: the evidence's task was deleted, and its reference goes to none
-- (ON DELETE SET NULL is an update, and a project's delete may delete that task first).
CREATE TRIGGER feature_check_kept BEFORE UPDATE ON feature_check
  WHEN NOT (OLD.evidence_task_id IS NOT NULL AND NEW.evidence_task_id IS NULL
    AND NEW.id IS OLD.id AND NEW.feature_id IS OLD.feature_id AND NEW.head IS OLD.head
    AND NEW.result IS OLD.result AND NEW.by_id IS OLD.by_id AND NEW.words IS OLD.words
    AND NEW.recorded_by_id IS OLD.recorded_by_id AND NEW.at IS OLD.at)
  BEGIN SELECT RAISE(ABORT, 'a check is kept as it was recorded'); END;
CREATE TRIGGER feature_landing_written_once BEFORE INSERT ON feature_landing
  WHEN EXISTS (SELECT 1 FROM feature_landing WHERE id = NEW.id)
  BEGIN SELECT RAISE(ABORT, 'a landing is kept as it happened'); END;
CREATE TRIGGER feature_check_written_once BEFORE INSERT ON feature_check
  WHEN EXISTS (SELECT 1 FROM feature_check WHERE id = NEW.id)
  BEGIN SELECT RAISE(ABORT, 'a check is kept as it was recorded'); END;
-- Deleted only with its feature: by then the feature's own row is gone.
CREATE TRIGGER feature_landing_stays BEFORE DELETE ON feature_landing
  WHEN EXISTS (SELECT 1 FROM task WHERE id = OLD.feature_id)
  BEGIN SELECT RAISE(ABORT, 'a landing is kept as it happened'); END;
CREATE TRIGGER feature_check_stays BEFORE DELETE ON feature_check
  WHEN EXISTS (SELECT 1 FROM task WHERE id = OLD.feature_id)
  BEGIN SELECT RAISE(ABORT, 'a check is kept as it was recorded'); END;

-- Every reference above is found by an index. A delete looks for the rows that name each row
-- it takes: without one, a project's delete reads the whole table once for every task.
CREATE INDEX task_of_task ON task (of_task) WHERE of_task IS NOT NULL;
CREATE INDEX task_feature ON task (feature_id) WHERE feature_id IS NOT NULL;
CREATE INDEX task_copy ON task (copy_id) WHERE copy_id IS NOT NULL;
CREATE INDEX participant_copy ON participant (copy_id) WHERE copy_id IS NOT NULL;
CREATE INDEX copy_project ON copy (project_id);
CREATE INDEX copy_from ON copy (from_copy_id) WHERE from_copy_id IS NOT NULL;
CREATE INDEX copy_into ON copy (into_copy_id) WHERE into_copy_id IS NOT NULL;
CREATE INDEX feature_copy ON feature (copy_id) WHERE copy_id IS NOT NULL;
CREATE INDEX feature_landing_feature ON feature_landing (feature_id);
CREATE INDEX feature_landing_by ON feature_landing (by_id);
CREATE INDEX feature_check_feature ON feature_check (feature_id);
CREATE INDEX feature_check_by ON feature_check (by_id);
CREATE INDEX feature_check_recorded ON feature_check (recorded_by_id);
CREATE INDEX feature_check_evidence ON feature_check (evidence_task_id)
  WHERE evidence_task_id IS NOT NULL;
