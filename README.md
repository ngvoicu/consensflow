# The update feeds

This branch holds the two files the installed ConsensFlow apps read to learn of a new release:
`alpha/latest.json` and `stable/latest.json`. Every commit on it is one feed move, made by the
`Feeds` workflow of this repository from the releases it publishes, and by nothing else: nobody
pushes to it by hand. A ruleset forbids deleting it and any update that is not a fast-forward.
