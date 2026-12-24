use crate::cli::Args;
use argh::FromArgs;

#[test]
fn refuses_both_caption_sources() {
    let args = Args::from_args(
        &["land2port"],
        &["--captions-file", "local.srt", "--add-captions"],
    )
    .unwrap();
    let error = args.caption_source().unwrap_err().to_string();
    assert!(error.contains("--captions-file"), "{error}");
    assert!(error.contains("--add-captions"), "{error}");
}

#[test]
fn rejects_invalid_minimum_split_durations() {
    for value in ["-1", "NaN", "inf", "-inf"] {
        match Args::from_args(&["land2port"], &["--min-split-duration", value]) {
            Ok(_) => panic!("accepted --min-split-duration {value}"),
            Err(error) => assert!(error.output.contains("--min-split-duration"), "{error:?}"),
        }
    }
}
