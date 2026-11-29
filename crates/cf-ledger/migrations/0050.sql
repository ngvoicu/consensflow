-- A closed question's wait ends on its recipient's own act, not on another
-- coordinator's words reaching the member (leads step 5). Those words still
-- release the task's hold on new words (`question_binding.closed` leaves 2),
-- so the wait itself keeps that it goes on:
--   goes_on        1 where another coordinator's words released the task's hold
--                  and neither the recipient, the person nor the task's end has
--                  ended the wait since. A wait written before this has 0 and
--                  reads as it did: it goes on while its binding is 2.
ALTER TABLE question_wait ADD COLUMN goes_on INTEGER NOT NULL DEFAULT 0;
