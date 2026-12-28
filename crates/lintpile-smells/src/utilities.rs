//! Register embedded C++ utilities once per load, including project-only loads.
use anyhow::{ensure, Result};
use ast_grep_config::{
    DeserializeEnv, GlobalRules, RuleConfig, SerializableGlobalRule, SerializableRuleConfig,
};
use ast_grep_language::SupportLang;

pub(super) struct Utilities {
    cpp: GlobalRules,
    names: Vec<String>,
    empty: GlobalRules,
}

impl Utilities {
    pub(super) fn embedded(inputs: &mut blake3::Hasher) -> Result<Self> {
        let mut utilities = Vec::new();
        for source in [
            include_str!("utilities/cpp-direct-call.yaml.inc"),
            include_str!("utilities/unreal-tick-site.yaml.inc"),
            include_str!("utilities/unreal-tick-call.yaml.inc"),
        ] {
            inputs.update(blake3::hash(source.as_bytes()).as_bytes());
            let utility: SerializableGlobalRule<SupportLang> = ast_grep_config::from_str(source)?;
            ensure!(utility.language == SupportLang::Cpp, "expected C++ utility");
            utilities.push(utility);
        }
        Ok(Self {
            names: utilities.iter().map(|u| u.id.clone()).collect(),
            cpp: DeserializeEnv::parse_global_utils(utilities)?,
            empty: GlobalRules::default(),
        })
    }

    pub(super) fn compile(
        &self,
        rule: SerializableRuleConfig<SupportLang>,
    ) -> Result<RuleConfig<SupportLang>> {
        // A file can mix languages. ast-grep doesn't limit a global utility
        // to its own grammar, so select a registry per document.
        let registry = if rule.language == SupportLang::Cpp {
            if let Some(locals) = &rule.core.utils {
                for name in &self.names {
                    ensure!(
                        !locals.contains_key(name),
                        "reserved C++ utility {name} in {}",
                        rule.id
                    );
                }
            }
            &self.cpp
        } else {
            &self.empty
        };
        RuleConfig::try_from(rule, registry)
            .map_err(|e| anyhow::anyhow!("ast-grep YAML rule error: {e:?}"))
    }
}

#[cfg(test)]
mod tests;
