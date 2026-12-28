---
name: l6-patch-authoring
description: Create, modify, or qualify a firmware patch for the Zoom LiveTrak L6 or L6max in this repository. Covers local scaffolding, guarded hooks, SD modules, effects, and emulator validation.
---

# LiveTrak patch authoring

Read the repository's [AGENTS.md](../../../AGENTS.md) and
[patch authoring guide](../../../docs/development/creating-a-patch.md).
Start by identifying the model, stock revision, delivery mode, and observable
behavior. Reuse an existing patch, hook site, or fixture before adding one.

- Use `cargo l6patch new NAME` for a new package. Set the model and delivery
  explicitly when the behavior is model- or loader-specific. Use `--effect`
  for an L6max effect replacement and repeat `--requires PACKAGE` to bundle
  patch libraries.
- Use [l6ctl](../../../docs/development/tools/l6ctl.md) on an existing guest
  with a control socket. For an isolated observation, use a
  [l6dbg recipe](../../../docs/development/tools/l6dbg.md).
- Translate the observation to a focused [l6test case](../../../docs/development/tools/l6test.md)
  with a typed assertion, prepared state, and reviewed OLED reference when
  relevant. Check `results.json` before reporting a result, and commit the baseline diff the run leaves.
  Iterate on the [high-level emulator](../../../docs/development/tools/l6-host-hle.md#when-to-use-the-hle)
  when the cases run there, and qualify on QEMU.
- Read the [patch API](../../../docs/development/patch-api.md) before choosing a
  hook. Put verified model-and-revision firmware facts in the shared firmware
  API, typed per its [firmware declarations](../../../docs/development/patch-api.md#firmware-declarations)
  rules (functions, typed variables, newtypes for firmware values); keep the
  patch's own state, IDs and chosen memory in the patch.
  Use [`static_buffers!`](../../../docs/development/patch-api.md#boot-reserved-static-buffers)
  for large boot-reserved buffers in firmware-installed patches.
  For custom DSP, read the [effect contract](../../../docs/development/effect-replacements.md).
- Keep firmware, SD images, state, and raw diagnostic output local. Scope
  claims to the cases, model, revision, and backend that actually ran.
- Update the patch's `docs/` with technical details about implementation,
  firmware compatibility, resource use, build commands, and validation. Remove
  unused scaffolder-generated files and temporary generator output before
  handing over the patch. See [Document and publish](../../../docs/development/creating-a-patch.md#document-and-publish).
