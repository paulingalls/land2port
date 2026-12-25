Bump: patch

With stacked face following, history smoothing can open on one fixed crop
when two faces soon settle into it within the split minimum. Each side can
clip up to a quarter of the narrower face's width until they settle.

In any smoothing mode, a two-face split that shows most of one face in both
panes can separate the faces. A pane can zoom in at 9:8 to keep the other face
out. The original split stays if either pane would be too narrow or a face
would fit too tightly.

Release steps: Standard release.
