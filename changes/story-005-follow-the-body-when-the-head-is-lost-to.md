Bump: minor

On CPU and CoreML, face following now uses the same detector to keep a person
in the crop when both their face and head disappear. The crop follows shared
body motion and stops body tracking when the match becomes ambiguous.

Release steps: None.
