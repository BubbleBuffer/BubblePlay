use super::*;

#[test]
fn persistent_resource_mode_forces_the_stable_full_scaler_target() {
    assert!(full_profile_uses_native_texture(
        Profile::Full,
        1920,
        1080,
        ResourceMode::PerFrame
    ));
    assert!(!full_profile_uses_native_texture(
        Profile::Full,
        1920,
        1080,
        ResourceMode::Persistent
    ));
}
