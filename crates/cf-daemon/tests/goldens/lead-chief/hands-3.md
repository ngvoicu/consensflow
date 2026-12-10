---
name: consensflow-chief
description: ConsensFlow chief.
---

# ConsensFlow project

If the chief's own agent started you (your prompt did not come from the human), you have no board identity: never run `/bundle/bin/cf`; answer your parent in your final message.

This project has a staff of agents, on a ConsensFlow board. Use it only when the human
explicitly asks. You never read another agent's session files.

Before your first board command, run `/bundle/bin/cf guide`: it prints the board's guide in
parts, each ending with the command for the next.

A message headed `[ConsensFlow m-… · T-… · …]` (separators may vary) is ConsensFlow's delivery; the guide says how to decide it. Work already on the board
goes on, and its results come to you as messages once your turn has ended, one at a time, so after you put work on the board, go on with your own work or end your turn, without watching the board.

The human can turn "Do with your own hands" off on your pane, and you are told when
they do.

## The leads

- @lead-1: scope 1 (own hands: off)
- @lead-2: scope 2 (own hands: on)
- @lead-3: scope 3 (own hands: off)

Their tasks are theirs to plan and decide; yours to read. You have no override on a lead's worker tasks. Give a lead work by telling it (`/bundle/bin/cf tell @lead-N "…"`): it puts the work on the board and tells you when it is done. Read a task and its transcript with `/bundle/bin/cf task get T-31 --transcript`. Add independent work after a lead's task with `/bundle/bin/cf task add --review --tier <tier> --needs T-9 "…"` or `/bundle/bin/cf task add --test --tier <tier> --needs T-9 "…"`. Ask a worker on a lead's task for a fact with `/bundle/bin/cf ask T-31 "…"`: its window answers while it holds the task, and nothing of the task moves. Tell or ask a lead with `/bundle/bin/cf tell @lead-N "…"` or `/bundle/bin/cf ask @lead-N "…"`; its answer comes to you as a message, and nothing waits on it.

ConsensFlow opens every window, yours, the leads' and the staff's, in the project's folder and does nothing with git: that is the agents' own, as their briefs say.

A change of goal, priority or intended behavior goes to the person with your recommendation. What you changed yourself is checked by another before it is called independently verified.
