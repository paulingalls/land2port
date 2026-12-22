# Constraints

Reversing one of these makes it a different project. Cap the entire UTF-8 file at
4,000 bytes to fit Codex's 10,000-byte SessionStart hook limit. Reviewers enforce
these and cite the item. A rule a hook or the plugin already enforces is a second
copy: delete it.

1. **Test behavior at the outermost boundary that reaches it, once.** When an
   integration or acceptance test covers a behavior, delete the unit tests that
   duplicate it. Unit tests are TDD scaffolding, not a permanent asset.
2. **Each kept test earns its place.** Name each test's behavior and boundary.
   Each kept test catches a defect no other test catches: remove the code it
   covers and it goes red where the others stay green. Delete a test a higher
   boundary covers. Never compress a test, drop an assertion or why-comment,
   or move test data where it is not counted, to save lines. The commit hook
   finishes in under a minute; everything slower runs at push, at sprint close,
   or nightly. A slow test is a defect in the test.
3. **A guard is fault-injected once, when it is added, in its own test file,
   and only if its failure would be silent or corrupting.** No tests of tests,
   no meta-tests of gates, no proof that a check's corpus is non-empty. A loud
   failure needs no guard at all.
4. **Small files: target 300 lines, hard cap 500, tests included.** An agent
   reads one file whole. Meet the cap by moving out a second responsibility that
   changes for its own reason, never by cutting at a line count.
   `crop.rs`, `image.rs`, `video_processor_utils.rs` and `audio.rs` already
   exceed the cap: a change there must not grow them.
5. **Comments carry only what a test or a name cannot**: the why, an external
   constraint, a rejected design. Restates the code or narrates history: delete.
6. **Fail fast, fail loud.** Raise instead of returning None or empty; no
   fallback that masks a defect.
7. **Run it before you write it down.** A plan, card, review or decision that
   claims what code does has read or executed that code first.
8. **Walk every shipped path before release.** A test fixture does not verify
   a user-facing or agent-instructed path; execute it end to end.
9. **Keep the subject of the shot.** Weigh faces, motion, bodies and text in
   context. No rule tied to one video, person, coordinate or resolution; check
   footage the change was not tuned on.
10. **Respect the selected mode.** Stacking is opt-in. Object choice, text
    priority and headless runs keep their meaning. Detect motion and cuts on
    source pixels, before overlays; a cut starts a new scene.
11. **Every decoded frame leaves once, in order, at its source time.** Smoothing
    may delay frames, never drop, duplicate or retime them. Captions and audio
    share that clock. A failed or empty encode is an error.
12. **No model weights in the repository or image.** The code is MIT; the
    weights are AGPL/GPL, fetched at run time (`NOTICE.md`).
13. **The repository is public.** Commit no footage, transcripts, clip names,
    people's names, personal paths or cloud project ids. Tests synthesize media.
14. **Nothing uploads or spends unasked.** `--add-captions` sends audio to a paid
    API, so no test or hook passes it. Cloud jobs need approval.
15. **One manifest builds macOS (CoreML) and Linux (CUDA, TensorRT).** Prove the
    provider ran before claiming acceleration.
