//! Register embedded utilities by grammar once per load, including project-only loads.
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

pub(super) struct Utilities {
    registries: HashMap<SupportLang, Registry>,
    empty: GlobalRules,
}

impl Utilities {
    pub(super) fn embedded(inputs: &mut blake3::Hasher) -> Result<Self> {
        let scripts = include_str!("utilities/script-call.yaml.inc");
        inputs.update(blake3::hash(scripts.as_bytes()).as_bytes());
        let mut embedded: Vec<SerializableGlobalRule<SupportLang>> =
            ast_grep_config::from_str(scripts)?;
        for source in [
            include_str!("utilities/cpp-direct-call.yaml.inc"),
            include_str!("utilities/unreal-tick-site.yaml.inc"),
            include_str!("utilities/unreal-tick-call.yaml.inc"),
        ] {
            inputs.update(blake3::hash(source.as_bytes()).as_bytes());
            let utility: SerializableGlobalRule<SupportLang> = ast_grep_config::from_str(source)?;
            ensure!(utility.language == SupportLang::Cpp, "expected C++ utility");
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

    pub(super) fn compile(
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
mod tests;
