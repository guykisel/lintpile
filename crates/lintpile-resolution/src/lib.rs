//! Cross-file lookup for explicit, additive target inventories. Callers
//! retain use locations and decide whether the evidence warrants a finding.
pub mod assignment;
pub mod discovery;
pub mod footprint;
pub mod references;
pub mod resolution;
mod unity;
pub mod unity_assemblies;
pub mod unity_scripts;
