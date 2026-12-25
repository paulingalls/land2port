Bump: patch

With stacked face following, frame only the larger of two layout faces when the
smaller is less than a third as wide as it is tall and within 0.2% of the source
width of either side. This includes a pair left after dropping a small third
face and leaves out a person mostly outside the picture. Across 134 logs,
side-face width-to-height ratios included 0.16, 0.18 and 0.28, then 0.40 and
above. Whole faces are near 0.7. The side rule takes precedence over the
four-times area rule and can preserve the opening split during a walk-out.

Release steps: Standard release.
