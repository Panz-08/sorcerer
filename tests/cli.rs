//! End-to-end checks for the `sorce` binary.

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn version_and_doctor_work() {
    Command::cargo_bin("sorce")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("sorce 0.2.0"));

    Command::cargo_bin("sorce")
        .unwrap()
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("built-in engine"))
        .stdout(predicate::str::contains("external backends"));
}

#[test]
fn formats_json_lists_png() {
    let output = Command::cargo_bin("sorce")
        .unwrap()
        .args(["formats", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(json.is_array());
    assert!(text.contains("png"));
}

#[test]
fn bare_png_to_pdf_uses_convert_shorthand() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("pixel.png");
    let output = dir.path().join("pixel.pdf");

    image::RgbaImage::from_pixel(16, 16, image::Rgba([220, 40, 90, 255]))
        .save(&input)
        .unwrap();

    Command::cargo_bin("sorce")
        .unwrap()
        .arg(&input)
        .args(["-o", output.to_str().unwrap()])
        .assert()
        .success();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
}

fn write_noise_png(path: &std::path::Path, width: u32, height: u32) {
    let mut img = image::RgbaImage::new(width, height);
    let mut state = 0x9e37_79b9u32;
    for y in 0..height {
        for x in 0..width {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = (state >> 24) as u8;
            let g = (state >> 16) as u8;
            let b = (state >> 8) as u8;
            img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    img.save(path).unwrap();
}

#[test]
fn shrink_png_to_jpeg_under_target() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("noise.png");
    let output = dir.path().join("small.jpg");
    write_noise_png(&input, 640, 480);

    Command::cargo_bin("sorce")
        .unwrap()
        .arg("shrink")
        .arg(&input)
        .args(["-o", output.to_str().unwrap(), "--max", "30kb", "--quiet"])
        .assert()
        .success();

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.len() as u64 <= 30 * 1024);
    assert!(image::open(&output).is_ok());
}

#[test]
fn shrink_defaults_to_min_jpg_alongside_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("photo.png");
    write_noise_png(&input, 320, 240);
    let expected = dir.path().join("photo.min.jpg");

    Command::cargo_bin("sorce")
        .unwrap()
        .args(["shrink"])
        .arg(&input)
        .args(["--max", "40kb", "--quiet"])
        .assert()
        .success();

    assert!(expected.exists());
    assert!(std::fs::metadata(&expected).unwrap().len() <= 40 * 1024);
    assert!(image::open(&expected).is_ok());
}

#[test]
fn shrink_rejects_invalid_max_size() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("tiny.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 20, 30, 255]))
        .save(&input)
        .unwrap();

    Command::cargo_bin("sorce")
        .unwrap()
        .arg("shrink")
        .arg(&input)
        .args(["--max", "nonsense"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid size"));
}

#[test]
fn shrink_supports_avif_and_the_sh_alias() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("noise.png");
    write_noise_png(&input, 160, 120);
    let expected = dir.path().join("noise.min.avif");

    Command::cargo_bin("sorce")
        .unwrap()
        .arg("sh")
        .arg(&input)
        .args(["--to", "avif", "--max", "64kb", "--quiet"])
        .assert()
        .success();

    assert!(expected.exists());
    assert!(std::fs::metadata(&expected).unwrap().len() <= 64 * 1024);
}

#[test]
fn shrink_recurses_and_ignores_non_images() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    write_noise_png(&dir.path().join("top.png"), 64, 64);
    write_noise_png(&nested.join("deep.png"), 64, 64);
    std::fs::write(dir.path().join("notes.txt"), "not an image").unwrap();

    Command::cargo_bin("sorce")
        .unwrap()
        .args(["shrink", "-r"])
        .arg(dir.path())
        .args(["--max", "80kb", "--quiet"])
        .assert()
        .success();

    assert!(dir.path().join("top.min.jpg").exists());
    assert!(nested.join("deep.min.jpg").exists());
    assert!(!dir.path().join("notes.min.jpg").exists());
}

#[test]
fn inspect_json_reports_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("tiny.png");
    image::RgbaImage::from_pixel(7, 5, image::Rgba([1, 2, 3, 255]))
        .save(&input)
        .unwrap();

    let output = Command::cargo_bin("sorce")
        .unwrap()
        .args(["inspect", "--json"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let record = json.as_array().unwrap().first().unwrap();
    assert_eq!(record["width"], 7);
    assert_eq!(record["height"], 5);
    assert_eq!(record["format"], "PNG");
}
