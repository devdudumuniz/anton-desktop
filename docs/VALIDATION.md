# Initial local dashboard build

Base: upstream Smooth 0.6.0, commit `f8599a83c7216d11eca02cb884f4af203839281f`.

The local CPU, memory and activity dashboard was cross-compiled in Docker for Windows x64. The build used a read-only source mount and no network access. A final check compared all 126 Cargo/source inputs with the recorded build inputs, with no differences.

- 163 tests passed: 146 core, 6 integration, 7 motion and 4 shapes.
- Activity validation covers schema, bounds, duplicate IDs, timestamps, completed tasks and expiry.
- Initial-profile tests cover local defaults and opt-in behaviour.
- Portuguese contains native translations of the new strings; the other non-English catalogs currently use English fallback text for those additions.
- PE: Windows x64 GUI, version 0.6.0, `asInvoker`, `uiAccess=false`, ASLR/DEP/high-entropy VA.
- 36 imported DLLs are Windows components; no MinGW, C++ or VC runtime DLL is required.
- Executable: 3,472,384 bytes.

SHA-256:

```text
939f07f0e89355e93a10668333e24ed2fc6b41842b0f79ad911158c82c23ba8a
```

Microsoft Defender's custom scan of this file completed on 2026-12-28; events 1000/1001 identify the same scan, and the collected event set contained no detection. This is a point-in-time observation, not a general security guarantee.

**Windows GUI acceptance is pending.** Unit tests and a successful cross-build do not certify the visual layout, native interaction, resource use or network behaviour of a running copy. Do not describe this build as visually homologated until those observations are recorded.

Home is still a transient Smooth panel: it may close when focus leaves it. The dashboard/settings identity makes it discoverable, but this fork does not claim full native caption/minimize/close semantics. Activity requires explicit publications from an executor; it does not automatically discover the internal tasks of arbitrary agent clients.
