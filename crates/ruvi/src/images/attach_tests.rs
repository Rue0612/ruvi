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
    let sent = images.take(1024);
    assert_eq!(
        sent,
        [pasted.display().to_string(), spaced.display().to_string()]
    );
    assert_eq!(images.notes(), [] as [String; 0]);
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
fn rejected_and_excess_images_record_typed_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("big.png");
    let svg = dir.path().join("diagram.svg");
    let mismatched = dir.path().join("photo.jpg");
    let mut big_bytes = png_bytes(10, 10);
    big_bytes.resize(2048, 0);
    fs::write(&big, big_bytes).unwrap();
    fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    fs::write(&mismatched, png_bytes(2, 3)).unwrap();

    let mut images = Attachments::default();
    let text = format!(
        "{}\n{}\n{}",
        big.display(),
        svg.display(),
        mismatched.display()
    );
    images.refresh(&text, None, 1024);
    assert_eq!(images.notes(), [] as [String; 0]);
    assert_eq!(images.warnings().len(), 3);
    assert!(images.warnings()[0].contains("big.png") && images.warnings()[0].contains("too large"));
    assert!(images.warnings()[1].contains("diagram.svg") && images.warnings()[1].contains("SVG"));
    assert!(
        images.warnings()[2].contains("photo.jpg")
            && images.warnings()[2].contains("does not match file extension")
    );
}

#[test]
fn images_past_max_limit_warn_while_ordinary_paths_stay_silent() {
    let dir = tempfile::tempdir().unwrap();
    let notes_txt = dir.path().join("notes.txt");
    let hosts_like = dir.path().join("hosts");
    fs::write(&notes_txt, "hello world").unwrap();
    fs::write(&hosts_like, "127.0.0.1 localhost").unwrap();

    let mut paths = Vec::new();
    for i in 1..=MAX_IMAGES + 1 {
        let p = dir.path().join(format!("shot-{i}.png"));
        fs::write(&p, png_bytes(2, 2)).unwrap();
        paths.push(p);
    }

    let mut text = format!(
        "check {} and ~/notes.txt and /etc/hosts\n",
        hosts_like.display()
    );
    for p in &paths {
        text.push_str(&p.display().to_string());
        text.push('\n');
    }

    let mut images = Attachments::default();
    images.refresh(&text, Some(dir.path()), 1024);
    assert_eq!(images.notes().len(), MAX_IMAGES);
    assert_eq!(images.warnings().len(), 1);
    assert!(
        images.warnings()[0].contains("shot-9.png")
            && images.warnings()[0].contains(&format!("at most {MAX_IMAGES} images"))
    );

    // Ordinary non-image paths alone produce no warnings.
    let mut plain = Attachments::default();
    plain.refresh(
        &format!(
            "see /etc/hosts and ~/notes.txt and {}",
            hosts_like.display()
        ),
        Some(dir.path()),
        1024,
    );
    assert_eq!(plain.notes(), [] as [String; 0]);
    assert_eq!(plain.warnings(), [] as [String; 0]);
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
    assert_eq!(sent, [kept.display().to_string()]);
    assert_eq!(images.notes(), [] as [String; 0]);

    // Cache was cleared on take, so refreshing again re-reads kept.png.
    let ((), after_submit_opens) =
        count_opens(|| images.refresh(&kept.display().to_string(), None, 1024));
    assert_eq!(after_submit_opens, 1);
}
