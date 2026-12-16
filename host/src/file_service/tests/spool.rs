use super::*;

#[test]
fn partial_and_final_files_carry_the_mark_of_the_web() {
    let dir = scratch("motw");
    let mut upload = receiving(&dir, "report.pdf", 5);
    upload.file.as_mut().unwrap().write_all(b"hello").unwrap();
    drop(upload.file.take());
    let motw = fs::read(format!("{}:Zone.Identifier", upload.partial.display())).unwrap();
    assert_eq!(motw, MOTW);
    let target = finalize_upload(&dir, &upload).unwrap();
    assert_eq!(target, dir.join("report.pdf"));
    assert_eq!(fs::read(&target).unwrap(), b"hello");
    let motw = fs::read_to_string(format!("{}:Zone.Identifier", target.display())).unwrap();
    assert!(motw.contains("ZoneId=3"), "{motw}");
    assert!(!upload.partial.exists());
    // A second upload of the same name gets " (1)".
    let mut again = receiving(&dir, "report.pdf", 1);
    again.file.as_mut().unwrap().write_all(b"x").unwrap();
    drop(again.file.take());
    assert_eq!(
        finalize_upload(&dir, &again).unwrap(),
        dir.join("report (1).pdf")
    );
    // Unsafe names never escape the directory.
    let mut evil = receiving(&dir, "..\\..\\evil.exe", 1);
    drop(evil.file.take());
    assert_eq!(finalize_upload(&dir, &evil).unwrap(), dir.join("evil.exe"));
    drop(fs::remove_dir_all(&dir));
}
