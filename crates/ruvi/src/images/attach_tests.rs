use std::fs;

use super::*;
use crate::images::info::count_opens;
use crate::images::info::tests::png_bytes;

#[test]
fn named_and_pasted_images_go_and_the_rest_stays_text() {
    let dir = tempfile::tempdir().unwrap();
    let spaced = dir.path().join("my shot.png");
    let pasted = dir.path().join("pasted-1.png");
    let fake = dir.path().join("fake.png");
    fs::write(&spaced, png_bytes(2, 3)).unwrap();
    fs::write(&pasted, png_bytes(4, 5)).unwrap();
    fs::write(&fake, "text").unwrap();
    let mut images = Attachments::default();
    let mark = images.add_pasted(pasted.clone());
    let text = format!("look {mark} and {}\n{}", fake.display(), spaced.display());
    images.refresh(&text, None, 1024);
    assert_eq!(
        images.notes(),
        [
            "image 1 · PNG · 4×5 · 1 KB",
            "my shot.png · PNG · 2×3 · 1 KB"
        ]
    );
    assert_eq!(
        images.problems(),
        ["fake.png · not sent: its content is not a PNG, JPEG, GIF or WebP image"]
    );
    let sent = images.take(1024);
    assert_eq!(
        sent.files,
        [pasted.display().to_string(), spaced.display().to_string()]
    );
    assert_eq!(sent.dropped, [] as [String; 0]);
    assert_eq!(images.notes(), [] as [String; 0]);
    assert_eq!(images.problems(), [] as [String; 0]);
}

#[test]
fn deleting_the_mark_drops_the_image_and_home_paths_open() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.png"), png_bytes(1, 1)).unwrap();
    let mut images = Attachments::default();
    images.add_pasted(dir.path().join("a.png"));
    images.refresh("nothing here", None, 1024);
    assert_eq!(images.notes(), [] as [String; 0]);
    images.refresh("'~/a.png'", Some(dir.path()), 1024);
    assert_eq!(images.notes().len(), 1);
}

#[test]
fn lone_line_paths_are_deduplicated_and_cached_across_edits() {
    let dir = tempfile::tempdir().unwrap();
    let valid = dir.path().join("shot.png");
    let invalid = dir.path().join("broken.png");
    let code = dir.path().join("main.rs");
    fs::write(&valid, png_bytes(10, 20)).unwrap();
    fs::write(&invalid, "not a png").unwrap();
    fs::write(&code, "fn main() {}").unwrap();

    let prompt = format!(
        "{}\n{}\n{}\n{}",
        valid.display(),
        invalid.display(),
        code.display(),
        invalid.display()
    );
    let paths: Vec<_> = named_paths(&prompt, None).collect();
    assert_eq!(paths, [valid.clone(), invalid.clone(), code.clone()]);

    let mut images = Attachments::default();
    let ((), first_opens) = count_opens(|| images.refresh(&prompt, None, 1024));
    assert_eq!(
        first_opens, 2,
        "valid.png and broken.png opened once each; main.rs never opened"
    );
    assert_eq!(images.notes(), ["shot.png · PNG · 10×20 · 1 KB"]);

    // Subsequent edits around the same paths reuse the cache with zero opens.
    let edited = format!("{prompt}\nextra words typed here");
    let ((), second_opens) = count_opens(|| images.refresh(&edited, None, 1024));
    assert_eq!(second_opens, 0);
    assert_eq!(images.notes(), ["shot.png · PNG · 10×20 · 1 KB"]);

    // Changing max_bytes invalidates the cache.
    let ((), resized_opens) = count_opens(|| images.refresh(&edited, None, 2048));
    assert_eq!(resized_opens, 2);
}

#[test]
fn take_revalidates_on_disk_and_clears_cache() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("kept.png");
    let deleted = dir.path().join("deleted.png");
    let corrupted = dir.path().join("corrupted.png");
    fs::write(&kept, png_bytes(4, 4)).unwrap();
    fs::write(&deleted, png_bytes(4, 4)).unwrap();
    fs::write(&corrupted, png_bytes(4, 4)).unwrap();

    let mut images = Attachments::default();
    let prompt = format!(
        "{} {} {}",
        kept.display(),
        deleted.display(),
        corrupted.display()
    );
    images.refresh(&prompt, None, 1024);
    assert_eq!(images.notes().len(), 3);

    // Mutate files on disk after they were cached.
    fs::remove_file(&deleted).unwrap();
    fs::write(&corrupted, "plain text").unwrap();

    // Editing before submit still uses the cache (zero disk opens).
    let ((), edit_opens) = count_opens(|| images.refresh(&format!("{prompt} ok"), None, 1024));
    assert_eq!(edit_opens, 0);
    assert_eq!(images.notes().len(), 3);

    // Submitting re-validates all attached images and drops invalid ones.
    let (sent, submit_opens) = count_opens(|| images.take(1024));
    assert_eq!(submit_opens, 3);
    assert_eq!(sent.files, [kept.display().to_string()]);
    assert_eq!(
        sent.dropped,
        [
            "deleted.png · not sent: no such file",
            "corrupted.png · not sent: its content is not a PNG, JPEG, GIF or WebP image"
        ]
    );
    assert_eq!(images.notes(), [] as [String; 0]);

    // Cache was cleared on take, so refreshing again re-reads kept.png.
    let ((), after_submit_opens) =
        count_opens(|| images.refresh(&kept.display().to_string(), None, 1024));
    assert_eq!(after_submit_opens, 1);
}

/// Every line of problems for `text`, with `/` as the home folder.
fn problems(text: &str) -> Vec<String> {
    let mut images = Attachments::default();
    images.refresh(text, Some(Path::new("/")), 1024);
    images.problems().to_vec()
}

#[test]
fn a_line_of_prose_is_not_taken_for_a_missing_image() {
    assert_eq!(
        problems("/tmp/none/a.png and /tmp/none/b.svg"),
        [
            "a.png · not sent: no such file",
            "b.svg · not sent: only PNG, JPEG, GIF and WebP images can go"
        ]
    );
    assert_eq!(
        problems("/tmp/none should look like docs/a.png"),
        [] as [String; 0]
    );
    assert_eq!(problems("/etc/hosts ~/notes.txt a.png"), [] as [String; 0]);
}

#[test]
fn a_problem_goes_once_the_file_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("late.png");
    let text = path.display().to_string();
    let mut images = Attachments::default();
    images.refresh(&text, None, 1024);
    assert_eq!(images.problems().len(), 1);
    fs::write(&path, "half written").unwrap();
    images.refresh(&text, None, 1024);
    assert!(images.problems()[0].contains("content"));
    fs::write(&path, png_bytes(1, 1)).unwrap();
    // Taking the path out of the text and putting it back looks again.
    images.refresh("", None, 1024);
    images.refresh(&text, None, 1024);
    assert_eq!(images.problems(), [] as [String; 0]);
    assert_eq!(images.notes().len(), 1);
}

#[test]
fn images_past_the_limit_and_many_problems_take_few_lines() {
    let dir = tempfile::tempdir().unwrap();
    let paths = |prefix: &str, count: usize| -> Vec<PathBuf> {
        (0..count)
            .map(|i| dir.path().join(format!("{prefix}{i}.png")))
            .collect()
    };
    let good = paths("good", MAX_IMAGES + 2);
    for path in &good {
        fs::write(path, png_bytes(1, 1)).unwrap();
    }
    let lines = |paths: &[PathBuf]| {
        let lines: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
        lines.join("\n")
    };
    let mut images = Attachments::default();
    images.refresh(&lines(&good[..MAX_IMAGES]), None, 1024);
    assert_eq!(images.problems(), [] as [String; 0]);
    images.refresh(&lines(&good), None, 1024);
    assert_eq!(images.notes().len(), MAX_IMAGES);
    assert_eq!(images.problems(), ["a message takes only 8 images"]);
    assert_eq!(images.take(1024).files.len(), MAX_IMAGES);

    images.refresh(&lines(&paths("gone", 6)), None, 1024);
    assert_eq!(images.problems().len(), MAX_PROBLEMS + 1);
    assert_eq!(images.problems()[MAX_PROBLEMS], "3 more images not sent");
}
