Bump: minor

On CPU and CoreML, face following can frame a person seen from behind after
they stand out for a quarter second. The first qualifying face takes over,
and confirmed graphics still letterbox with `--keep-text`.
Footage without faces converts more slowly: a 20-second 1080p clip with CoreML
took 18.5 seconds instead of 8.6. `--no-follow` avoids the cost.

Release steps: None.
