//! A pasted image goes to the PC as a file named like the web viewer names it
//! (`Pasted image YYYY-MM-DD HH-MM-SS.png`, UTC). The bytes wait in a folder of their own in the
//! temp folder until the upload row finishes; the hub then deletes them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const FOLDER: &str = "BubblePlay-paste";

fn paste_root() -> PathBuf {
    std::env::temp_dir().join(FOLDER)
}

/// A file this module made (its folder is inside the paste folder).
pub(super) fn is_paste_temp(path: &Path) -> bool {
    path.parent()
        .and_then(Path::parent)
        .is_some_and(|root| root == paste_root())
}

/// The web viewer's name of a pasted image, from seconds since 1970.
pub(super) fn image_name(secs: u64) -> String {
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from a day count (proleptic Gregorian, 1970-01-01 is day 0).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "Pasted image {year:04}-{month:02}-{day:02} {:02}-{:02}-{:02}.png",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Writes the image where the upload reads it from. None when the disk refuses.
pub(super) fn write_image(png: &[u8]) -> Option<PathBuf> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let dir = paste_root().join(format!(
        "{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(image_name(secs));
    std::fs::write(&path, png).ok().map(|()| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_image_is_named_as_the_web_viewer_names_it() {
        assert_eq!(image_name(0), "Pasted image 1970-01-01 00-00-00.png");
        assert_eq!(image_name(1_709_251_199), "Pasted image 2024-02-29 23-59-59.png");
        assert_eq!(image_name(1_797_338_096), "Pasted image 2026-12-15 12-34-56.png");
    }
}
