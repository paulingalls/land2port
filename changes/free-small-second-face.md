Bump: patch

With stacked face following, frame only the larger of two faces when its area
is at least four times the smaller's, including the pair left by the small-third
rule. In 11 of 12 logged shots with a typical ratio of at least 4:1, the smaller
face was in the background. A distant second person can be left out. History
smoothing also skips an opening split if the second face becomes small within
the split minimum. A zero minimum disables that opening check.

Release steps: Standard release.
