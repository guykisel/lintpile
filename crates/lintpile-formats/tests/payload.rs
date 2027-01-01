use lintpile_formats::payload::{
    compare, Identity, Invalid, Observation, Outcome, Requirement, Scope,
};

const SCOPE: Scope<'static> = Scope {
    target: "base",
    revision: "v1",
};
const REQUIRED: (&str, Requirement) = ("dry", Requirement::Required);

#[test]
fn repeated_identities_keep_independent_evidence() {
    let digest = "ab".repeat(32);
    let expected = Identity::new(72, &digest).unwrap();
    let other = "cd".repeat(32);
    let result = compare(
        SCOPE,
        SCOPE,
        [
            REQUIRED,
            ("wet", Requirement::Required),
            ("snow", Requirement::Optional),
            ("dlc", Requirement::Optional),
            ("absent", Requirement::Required),
            ("short", Requirement::Required),
            ("partial", Requirement::Required),
            ("failed", Requirement::Required),
        ],
        ["dry", "wet", "short"].map(|path| (path, expected)),
        [
            ("dry", Observation::Complete(expected)),
            (
                "wet",
                Observation::Complete(Identity::new(72, &other).unwrap()),
            ),
            ("snow", Observation::Complete(expected)),
            ("extra", Observation::Complete(expected)),
            (
                "short",
                Observation::Complete(Identity::new(71, &digest).unwrap()),
            ),
            ("partial", Observation::BudgetExceeded),
            ("failed", Observation::Unavailable),
        ],
    )
    .unwrap();
    assert_eq!(result.len(), 9);
    for (path, status) in [
        ("dry", Outcome::Verified),
        ("wet", Outcome::WrongDigest),
        ("snow", Outcome::UnknownReference),
        ("dlc", Outcome::OmittedOptional),
        ("absent", Outcome::MissingRequired),
        ("extra", Outcome::Unexpected),
        ("short", Outcome::WrongSize),
        ("partial", Outcome::BudgetExceeded),
        ("failed", Outcome::Unavailable),
    ] {
        assert_eq!(result[path], status, "{path}");
    }
}

#[test]
fn refuse_ambiguous_or_unbound_evidence() {
    let digest = "a".repeat(64);
    let id = Identity::new(0, &digest).unwrap();
    let reference = ("dry", id);
    let actual = ("dry", Observation::Complete(id));
    for result in [
        compare(SCOPE, SCOPE, [REQUIRED; 2], [reference], [actual]),
        compare(SCOPE, SCOPE, [REQUIRED], [reference; 2], [actual]),
        compare(SCOPE, SCOPE, [REQUIRED], [reference], [actual; 2]),
    ] {
        assert_eq!(result, Err(Invalid::Duplicate));
    }
    assert_eq!(
        compare(SCOPE, SCOPE, [], [], []),
        Err(Invalid::NoRequiredPaths)
    );
    assert_eq!(
        compare(SCOPE, SCOPE, [REQUIRED], [("other", id)], []),
        Err(Invalid::UnapprovedReference)
    );
    let blank = Scope {
        revision: " ",
        ..SCOPE
    };
    assert_eq!(
        compare(blank, blank, [REQUIRED], [], []),
        Err(Invalid::Scope)
    );
    for bad in [
        "",
        "é",
        &digest[..63],
        &digest.to_uppercase(),
        &"g".repeat(64),
    ] {
        assert!(Identity::new(72, bad).is_none());
    }
}
