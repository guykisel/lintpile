//! Wire versions are open integers. Table readers require a known layout.

#[derive(Clone, Copy)]
pub(super) struct Legacy(i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CustomVersions {
    EnumTags,
    NamedGuids,
    Optimized,
}

impl Legacy {
    pub(super) fn new(raw: i32) -> Option<Self> {
        (-16..0).contains(&raw).then_some(Self(raw))
    }

    // Only -4 omits the compatibility word; -5 restored it.
    pub(super) fn has_ue3_version(self) -> bool {
        self.0 != -4
    }

    // Unlike UE4 and UE5, legacy versions decrease as fields are added.
    pub(super) fn has_ue5_version(self) -> bool {
        self.0 <= -8
    }

    pub(super) fn custom_versions(self) -> Option<CustomVersions> {
        match self.0 {
            ..=-6 => Some(CustomVersions::Optimized),
            -5..=-3 => Some(CustomVersions::NamedGuids),
            -2 => Some(CustomVersions::EnumTags),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ue4(pub(super) i32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ue5(pub(super) i32);

#[derive(Clone, Copy)]
pub(super) struct PackageLayout {
    ue4: Ue4,
    ue5: Ue5,
}

impl PackageLayout {
    pub(super) fn new(ue4: Ue4, ue5: Ue5) -> Self {
        Self { ue4, ue5 }
    }

    pub(super) fn has_saved_hash(self) -> bool {
        self.ue5 >= Ue5(1016)
    }

    pub(super) fn has_soft_object_paths(self) -> bool {
        self.ue5 >= Ue5(1008)
    }

    // PackageFileSummary serializes cell counts/offsets, then metadata,
    // before DependsOffset. Older string-based references are unsupported.
    pub(super) fn before_depends(self) -> Option<usize> {
        match (self.ue4, self.ue5) {
            (Ue4(514..=522), Ue5(0)) | (Ue4(520..=522), Ue5(1000..=1013)) => Some(0),
            (Ue4(520..=522), Ue5(1014)) => Some(4),
            (Ue4(520..=522), Ue5(1015..=1018)) => Some(20),
            _ => None,
        }
    }

    pub(super) fn has_localization_id(self, flags: u32) -> bool {
        const FILTER_EDITOR_ONLY: u32 = 0x8000_0000;
        self.ue4 >= Ue4(516) && flags & FILTER_EDITOR_ONLY == 0
    }

    pub(super) fn has_gatherable_text(self) -> bool {
        self.ue4 >= Ue4(459)
    }

    pub(super) fn has_name_hashes(self) -> bool {
        self.ue4 >= Ue4(504) || self.ue5 > Ue5(0)
    }

    // Pin known file versions through UE 5.9; recheck the serializer before extending.
    pub(super) fn import_stride(self) -> Option<usize> {
        const NON_OUTER_PACKAGE_IMPORT: i32 = 520;
        const OPTIONAL_RESOURCES: i32 = 1003;
        match (self.ue4, self.ue5) {
            (Ue4(214..NON_OUTER_PACKAGE_IMPORT), Ue5(0)) => Some(28),
            (Ue4(NON_OUTER_PACKAGE_IMPORT..=522), Ue5(0 | 1000..OPTIONAL_RESOURCES)) => Some(36),
            (Ue4(NON_OUTER_PACKAGE_IMPORT..=522), Ue5(OPTIONAL_RESOURCES..=1018)) => Some(40),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_fields_arrive_as_versions_decrease() {
        use CustomVersions::{EnumTags, NamedGuids, Optimized};
        for (raw, format, ue3, ue5) in [
            (-1, None, true, false),
            (-2, Some(EnumTags), true, false),
            (-3, Some(NamedGuids), true, false),
            (-4, Some(NamedGuids), false, false),
            (-5, Some(NamedGuids), true, false),
            (-6, Some(Optimized), true, false),
            (-7, Some(Optimized), true, false),
            (-8, Some(Optimized), true, true),
            (-16, Some(Optimized), true, true),
        ] {
            let version = Legacy::new(raw).unwrap();
            assert_eq!(version.custom_versions(), format);
            assert_eq!(version.has_ue3_version(), ue3);
            assert_eq!(version.has_ue5_version(), ue5);
        }
        for raw in [-17, 0] {
            assert!(Legacy::new(raw).is_none());
        }
    }

    #[test]
    fn summary_fields_are_independent_of_import_support() {
        let layout = |v4, v5| PackageLayout::new(Ue4(v4), Ue5(v5));
        assert!(!layout(458, 0).has_gatherable_text());
        assert!(layout(459, 0).has_gatherable_text());
        assert!(!layout(503, 0).has_name_hashes());
        assert!(layout(504, 0).has_name_hashes());
        assert!(layout(503, 1).has_name_hashes());
        assert!(!layout(515, 0).has_localization_id(0));
        assert!(layout(516, 0).has_localization_id(0));
        assert!(!layout(522, 1007).has_soft_object_paths());
        assert!(layout(522, 1008).has_soft_object_paths());
        assert_eq!(layout(213, 0).import_stride(), None);
        assert_eq!(layout(214, 0).import_stride(), Some(28));
        assert_eq!(layout(520, 999).import_stride(), None);
        assert_eq!(layout(520, 1000).import_stride(), Some(36));
    }
}
