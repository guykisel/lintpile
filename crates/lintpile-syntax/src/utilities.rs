//! Register embedded utilities by grammar once per load, including project-only loads.
//!
//! An independent host can compile just its own rule:
//!
//! ```
//! use ast_grep_language::{LanguageExt, SupportLang};
//! use lintpile_syntax::utilities::Utilities;
//! let utilities = Utilities::embedded(&mut blake3::Hasher::new())?;
//! let rule = utilities.compile(ast_grep_config::from_str(r"
//! id: project/review-play
//! language: CSharp
//! severity: hint
//! message: Review playback on $OWNER
//! rule:
//!   matches:
//!     lintpile-script-call:
//!       CALLEE: {pattern: $OWNER.Play}
//!  ")?)?;
//! let tree = SupportLang::CSharp.ast_grep("audio.Play(clip); Register(audio.Play);");
//! let root = tree.root();
//! let mut hits = root.find_all(&rule.matcher);
//! assert_eq!(hits.next().unwrap().text(), "audio.Play(clip)");
//! assert!(hits.next().is_none());
//! # Ok::<_, anyhow::Error>(())
//! ```
use anyhow::{ensure, Result};
use ast_grep_config::{
    DeserializeEnv, GlobalRules, RuleConfig, SerializableGlobalRule, SerializableRuleConfig,
};
use ast_grep_language::SupportLang;
use std::collections::HashMap;

struct Registry {
    rules: GlobalRules,
    names: Vec<String>,
}

/// Compiled matcher definitions, isolated by grammar. No diagnostic rules are registered.
pub struct Utilities {
    registries: HashMap<SupportLang, Registry>,
    empty: GlobalRules,
}

impl Utilities {
    /// Register the embedded utilities once per load and include their bytes in the caller's cache key.
    pub fn embedded(inputs: &mut blake3::Hasher) -> Result<Self> {
        let scripts = include_str!("utilities/script-call.yaml.inc");
        inputs.update(blake3::hash(scripts.as_bytes()).as_bytes());
        let mut embedded: Vec<SerializableGlobalRule<SupportLang>> =
            ast_grep_config::from_str(scripts)?;
        for (language, source) in [
            (
                SupportLang::Cpp,
                include_str!("utilities/cpp-direct-call.yaml.inc"),
            ),
            (
                SupportLang::Cpp,
                include_str!("utilities/unreal-tick-site.yaml.inc"),
            ),
            (
                SupportLang::Cpp,
                include_str!("utilities/unreal-tick-call.yaml.inc"),
            ),
            (
                SupportLang::Rust,
                include_str!("utilities/rust-local.yaml.inc"),
            ),
        ] {
            inputs.update(blake3::hash(source.as_bytes()).as_bytes());
            let utility: SerializableGlobalRule<SupportLang> = ast_grep_config::from_str(source)?;
            ensure!(
                utility.language == language,
                "expected {language:?} utility"
            );
            embedded.push(utility);
        }
        let mut groups = HashMap::new();
        for utility in embedded {
            groups
                .entry(utility.language)
                .or_insert_with(Vec::new)
                .push(utility);
        }
        let mut registries = HashMap::new();
        for (language, utilities) in groups {
            let names = utilities.iter().map(|u| u.id.clone()).collect();
            let rules = DeserializeEnv::parse_global_utils(utilities)?;
            registries.insert(language, Registry { rules, names });
        }
        Ok(Self {
            registries,
            empty: GlobalRules::default(),
        })
    }

    /// Compile a caller-supplied rule with only its grammar's utilities.
    pub fn compile(
        &self,
        rule: SerializableRuleConfig<SupportLang>,
    ) -> Result<RuleConfig<SupportLang>> {
        // A file can mix languages. ast-grep doesn't limit a global utility
        // to its own grammar, so select a registry per document.
        let registry = if let Some(registry) = self.registries.get(&rule.language) {
            if let Some(locals) = &rule.core.utils {
                for name in &registry.names {
                    ensure!(
                        !locals.contains_key(name),
                        "reserved {} utility {name} in {}",
                        if rule.language == SupportLang::Cpp {
                            "C++".to_owned()
                        } else {
                            format!("{:?}", rule.language)
                        },
                        rule.id
                    );
                }
            }
            &registry.rules
        } else {
            &self.empty
        };
        RuleConfig::try_from(rule, registry)
            .map_err(|e| anyhow::anyhow!("ast-grep YAML rule error: {e:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ast_grep_language::LanguageExt;

    #[test]
    fn local_keeps_the_use_and_initializer_ranges() -> Result<()> {
        let utilities = Utilities::embedded(&mut blake3::Hasher::new())?;
        let rule = utilities.compile(ast_grep_config::from_str(
            r"
id: project/inspect
language: Rust
severity: hint
message: Inspect $INIT
rule:
  kind: call_expression
  all:
    - pattern: inspect($ARG)
    - inside:
        matches:
          lintpile-rust-local:
            NAME: {pattern: $ARG}
            DECLARATION: {pattern: 'let $ARG = $INIT;'}
",
        )?)?;
        let source = "fn f() { /* π */ let x = read(); checkpoint(); inspect(x); }";
        let tree = SupportLang::Rust.ast_grep(source);
        let root = tree.root();
        let hit = root.find(&rule.matcher).expect("local argument");
        let init = hit.get_env().get_match("INIT").expect("initializer");
        assert_eq!(&source[init.range()], "read()");
        assert_eq!(&source[hit.range()], "inspect(x)");
        Ok(())
    }
}
