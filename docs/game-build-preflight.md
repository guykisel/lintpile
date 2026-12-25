# Game build preflight and artifact verification

Research and proposed rules, 2026-12-23. These are documented failure modes and individual incident reports. Their frequency in a studio needs measurement. See [CI stages and VCS snapshots](game-ci-research.md) and the [Unreal cook investigation](unreal-cook-research.md).

## Which failures can move earlier?

Run target-independent checks on the proposed submission. Evaluate platform rules against a named target, configuration, engine version and complete inventory. Keep a link from the failing asset or script to the setting that caused it. Reserve blocking for reproducible contradictions with all required inputs available.

| Failure | Earliest useful check | Boundary of the evidence |
|---|---|---|
| Unreal builds in editor, fails to package | Follow active module edges from a game target to UnrealEd or another editor-only module. Show the first crossing and dependency chain. | Arbitrary C# build rules need a resolved target manifest. Do not flag an inactive editor branch. [Reported failure](https://forums.unrealengine.com/t/unable-to-package-my-game-error-unable-to-instantiate-module-unrealed-unable-to-instantiate-unrealed-module-for-non-editor-targets/1620894) and [module documentation](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-modules) |
| Unreal reflection declarations absent from generated code | Identify headers with only dynamic delegate macros and no other UHT trigger. Suggest checking UDELEGATE. | Validate against the UHT manifest and pinned engine. Exclude comments, inactive blocks and included declarations. [Epic troubleshooting](https://dev.epicgames.com/documentation/unreal-engine/unreal-header-tool-for-unreal-engine) |
| Unreal content rename leaves broken references | Check old and new package identities, redirector destinations and unchanged referencers. | Use a fresh registry with mount mappings. Legitimate redirectors are common during migration. [Epic's dangling redirector examples](https://dev.epicgames.com/documentation/en-us/unreal-engine/asset-redirectors-in-unreal-engine) |
| Unity player assembly missing or cyclic | Resolve name and GUID references through metadata, folder ownership and assembly references, then apply platform and define constraints before checking cycles. | Include installed packages and compiler defines. [Unity references](https://docs.unity3d.com/6000.0/Documentation/Manual/assembly-definitions-referencing.html), [inspector](https://docs.unity3d.com/6000.0/Documentation/Manual/class-AssemblyDefinitionImporter.html) and [constraint report](https://discussions.unity.com/t/assembly-definition-not-loading-when-specifying-constraints/896544) |
| Unity Editor loads a plugin that fails in a player | Compare active plugin importer platform and CPU settings with native binary slices for the target. | Distinguish managed assemblies, native plugins and mixed assemblies. CPU agreement alone cannot prove runtime compatibility. [Plugin Inspector](https://docs.unity3d.com/6000.0/Documentation/Manual/PluginInspector.html) |
| Unity scene loses a prefab or texture after a move | Detect duplicate GUIDs, dropped metadata and unresolved serialized GUIDs across both sides of a rename. | Resolve packages and built-ins first. [Metadata](https://docs.unity3d.com/6000.0/Documentation/Manual/AssetMetadata.html) |
| Godot runs locally but a PCK lookup fails | Match literal res:// paths against exact spelling, including directories and case-only moves. | Handle remapped imports, resource UIDs and generated files. [PCK case sensitivity](https://docs.godotengine.org/en/4.4/tutorials/best_practices/project_organization.html) |
| Godot export omits JSON, CSV or text data | Join literal FileAccess reads to the selected preset's non-resource filters, exclusions and exported inventory. | Dynamic names and export plugins need a manifest. [Export filters](https://docs.godotengine.org/en/4.4/tutorials/export/exporting_projects.html) and [reported failure](https://forum.godotengine.org/t/loading-data-from-a-file-json-works-on-godot-3-5-2-but-not-on-hmtl5-export-itch-io/409) |
| Godot native extension missing for a platform | For the [4.4 and 4.8 implementations](ci-toolchains.md#godot-source-and-unity-documentation), select the matching explicit entry with the most tags per architecture. The first wins ties. Check engine compatibility, existence and CPU. | Test broad-first, equal-specificity and automatic discovery cases. Compare the [format documentation](https://docs.godotengine.org/en/stable/engine_details/engine_api/gdextension/gdextension_file.html) with the pinned implementation. |
| Unsupported engine and export combination | Check the chosen export preset against versioned platform support. Example: Godot 4 C# and Web under the documented support matrix. | Apply only to projects actually using C# and the matching engine version. [Godot C# restrictions](https://docs.godotengine.org/en/stable/tutorials/scripting/c_sharp/c_sharp_basics.html) |

[Lintpile's architecture pack](../crates/lintpile-arch/src/lib.rs) already collects Unity assembly names and raw reference strings. Add identity resolution and target selection before interpreting those edges. A good first shared diagnostic is a native library selected by Unity's importer or Godot's extension manifest whose machine type contradicts the target. The same evidence can be consumed from Unreal staging manifests.

## Binary and content checks without executing the artifact

Start with cheap, bounded reads supplied by the engine. Perform path and inventory checks even when large files are metadata-only. Request an additional bounded range when the format needs it. If unavailable, say which region was not inspected. Track recognized format, header consistency, payload validation and trust separately.

| Format or condition | Useful checks | Guard against false conclusions |
|---|---|---|
| [Git LFS pointer](https://github.com/git-lfs/git-lfs/blob/main/docs/spec.md) | Recognize pointer structure and declared size when a build expects real asset bytes. | Pointers are normal in the Git index. Require materialization only at a stage that consumes payloads. Distinguish missing virtualized data and unresolved provider bytes. |
| [PNG](https://www.w3.org/TR/png-3/) | Signature, first IHDR, dimensions, legal color type and bit depth, bounded chunk lengths. Check CRCs and IEND only when those bytes are available. | A valid prefix says nothing about the tail or compressed pixels. Keep power-of-two and memory rules separate from corruption. |
| [Windows PE](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) | Validate DOS header offset, PE signature, machine type, section bounds and format-specific directory offsets against file length. | A certificate table indicates data to inspect. It cannot establish trust. Managed AnyCPU is not an x86-only native plugin. |
| [ELF](https://refspecs.linuxfoundation.org/elf/elf.pdf) and [universal macOS binaries](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary) | Check expected format, architecture, word size, offset ranges and available slices. | An Android package may intentionally split ABIs. Evaluate a delivery set or exact target. |
| Unreal package | Compare summary, supported version, declared ranges and companion inventory with the selected package format. | Preserve unknown versions, incomplete prefixes and unsupported cooked formats as distinct outcomes. [Source inspection](unreal-cook-research.md#unrealassetstringify) |

Use checked arithmetic and cap record counts, sizes and nesting. Never allocate a buffer from an unchecked file length. Test short reads at every field boundary, huge counts, contradictory offsets, valid prefixes of larger files, extension mismatches and unknown revisions. Property tests should cover arbitrary bytes, deterministic results, bounded work and no writes. Validate positives against trusted producer tools. No plugin loading or asset rewriting is needed.

## Signing gates for release artifacts

Verify third-party binaries at intake and verify shipped products again after packaging and signing. Final verification cannot be replaced by an early source check. Different builds may require different publishers and different signing stages.

| Artifact | Reference verification | Additional release policy |
|---|---|---|
| Windows application EXE or DLL | [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) verify with application policy, all signatures and timestamp warnings, for example `signtool verify /pa /all /tw Game.exe` | Check intended publisher and timestamp policy. Preserve warnings separately. Catalog-signed files and drivers require their own policies. |
| macOS application | [Apple code signing](https://developer.apple.com/documentation/technotes/tn3161-inside-code-signing-certificates/) via `codesign --verify --deep --strict Game.app` | Evaluate signing identity and team against distribution requirements. Treat [notarization](https://developer.apple.com/documentation/security/resolving-common-notarization-issues) and distribution acceptance as separate checks. |
| Android APK | [Android apksigner](https://developer.android.com/tools/apksigner) via `apksigner verify --verbose --print-certs Game.apk` | Compare to approved app signing identities and rotation policy for supported SDK levels. Differentiate upload and distributed app keys. Use a separate flow for app bundles. |

These are proposed integration tests. No signing tool ran during this research. Use a trusted platform-specific runner or consume its verification report. Keep external processes out of pure rule crates. Never require signing keys for verification. Bind each report to the exact artifact digest, tool version, platform policy, trust environment and verification time. Recheck if bytes or trust context change. Restrict untrusted project input to data, with tools and arguments supplied by the runner.

Report separate outcomes for unsigned, invalid, valid but wrong publisher, policy satisfied, unsupported and indeterminate. Missing tools, timeouts, offline revocation checks and an unavailable trust store must never silently pass a required release gate. Keep ordinary developer checks offline. Make any online trust checks explicit in release CI.

Test with project-owned fixtures covering an expected signer, an unexpected test signer, unsigned output, an altered copy, multiple signatures, missing timestamps and unavailable verification. Include a stale report for an earlier build. Check both diagnostics and exit policy.

## Choosing the first checks using actual CI failures

Collect a representative period of failed runs per engine, target and pipeline stage. Group retries by change and first actionable cause. Include matched successful changes and a held-out period. Separate worker outages, licensing and infrastructure from source-detectable failures. Replay only inputs available at the proposed earlier stage.

Measure distinct failures caught, false alarms on successes, incomplete coverage, additional preflight time and delay to the original failure. Report elapsed time and worker minutes separately. Exclude downstream jobs that would not have run anyway. Track escaped defects with clean builds. Prioritize repeatable high-cost failures and retain ordinary builds while validating new rules.
