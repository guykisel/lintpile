fn check(version: i32, legacy_file_version: i32, header: Header) {
    // ruleid: project/rust-version-threshold
    if version >= 1016 {}
    // ruleid: project/rust-version-threshold
    if version > 1000 {}
    // ruleid: project/rust-version-threshold
    if legacy_file_version <= -8 {}
    // ruleid: project/rust-version-threshold
    if version < 1000 {}
    // ruleid: project/rust-version-threshold
    if 1015_i32 == header.file_version_ue5 {}
    // ruleid: project/rust-version-threshold
    if version != 1000 {}
    // ok: project/rust-version-threshold
    if version >= UE5_PACKAGE_SAVED_HASH {}
    // ok: project/rust-version-threshold
    if conversion > 1000 {}
    // ok: project/rust-version-threshold
    if conversion < 1000 {}
    // ok: project/rust-version-threshold
    if conversion != 1000 {}
    // ok: project/rust-version-threshold
    if version_count > 3 {}
    // ok: project/rust-version-threshold
    let samples = [1015, 1016, 1018];
    // ok: project/rust-version-threshold
    if version != other_version {}
}
