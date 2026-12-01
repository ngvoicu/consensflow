# agy fixtures

`live/` holds what agy 1.5.13 wrote and printed on gpt-oss-120b-medium in the kit's kept home
(T-1861, 2026-11-21), scrubbed of paths, ids and the account: `models.txt` (`agy models`, tab
separated), and for three short runs the conversation's `transcript_full.jsonl`, the screen as the
terminal drew it (`screen.txt`, escapes stripped, `@@<seconds>` marks where the pty gave output),
and for the interrupted run the hook events `cf hook capture` wrote (`events.jsonl`).
`ok`: one plain answer. `tool`: a shell call and its answer. `interrupted`: an Escape mid-turn,
then a second message. `trust`: the folder trust dialog at the first start. `paste`: a half-typed line emptied with Control-U, then a three-line bracketed paste sent with Enter (it arrived as one message).
