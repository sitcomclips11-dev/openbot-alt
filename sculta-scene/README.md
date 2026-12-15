# Sculta × OpenCode × Antigravity — realistic scene

A proper, strict-watertight 3D room scene modelled with **Sculta v0.4.7**
(headless pure-Rust polyhedral engine), wired into **OpenCode** and
**Google Antigravity** (all latest, Dec 2026), and rendered/exported in
five formats.

![ISO render](output/scene-iso.png)

## What was installed (all verified live on this machine)

| Piece | Version | Path / source |
|---|---|---|
| Sculta (native CLI + MCP) | **0.4.7** (latest release, 14 Dec 2026) | `~/.local/opt/sculta-0.4.7/{sculta,sculta-mcp}`, symlinked to `~/.local/bin/` |
| Sculta (npm WASM, also verified) | 0.4.7 | `npx -y sculta-3d@0.4.7` → `sculta 0.4.7` |
| OpenCode | **v2.5.1** (`opencode upgrade` → "already installed", i.e. latest) | `~/.opencode/bin/opencode` |
| Antigravity CLI (`agy`) | **1.5.31** (updated in-place via `agy update`: 1.5.30 → 1.5.31) | `~/.local/bin/agy` |
| Antigravity App | **2.41.1** (official Linux-x64 archive from antigravity.google/download) | `~/Applications/antigravity-2.41.1/Antigravity-x64/antigravity`, `~/.local/bin/antigravity` → it (old 2.11-era install kept at `~/Applications/antigravity-app/`) |
| Antigravity IDE | 2.10.0 (official Linux-x64 archive) | `~/Applications/antigravity-ide-2.10.0/` |

Native Sculta download was checksum-verified against the release
`sculta-linux-x86_64-musl.sha256` (`6372c368…f29`, `sha256sum -c` → OK).
The upstream agent-setup smoke test (flanged plate, exact command from
`docs/agent-setup.md`) passes: `WT=ok NM=0 B=0 g=5`, section `loops=6`,
`planes(6)`, `cylinders(5)`, GLB/PNG/SVG written to `/tmp/sculta-setup-check/`.

## MCP wiring (exact config written)

**OpenCode** — global config `~/.config/opencode/opencode.json`
(added with `opencode mcp add sculta --global -- ~/.local/bin/sculta-mcp`):

```json
{ "mcp": { "servers": { "sculta": {
  "type": "local",
  "command": ["/home/ys01/.local/bin/sculta-mcp"] } } } }
```
`opencode mcp list` → `✓ sculta connected`. The tools (`sculta_eval`,
`sculta_inspect`, `sculta_tx`, `sculta_export`) went live in the running
OpenCode session immediately (config reloads live; no restart needed) and
were exercised with a strict probe eval + inspect + tx reset.

**Antigravity** — global config `~/.gemini/config/mcp_config.json`
(added with `agy mcp add sculta ~/.local/bin/sculta-mcp`; this file is the
documented global location for Antigravity App/IDE/CLI):

```json
{ "mcpServers": { "sculta": {
  "command": "/home/ys01/.local/bin/sculta-mcp", "disabled": false } } }
```
`agy mcp list` → `sculta  stdio  enabled`.

Pre-edit backups of both config trees are in `~/.config-backups/`
(`opencode-20261216-024432`, `gemini-antigravity-20261216-024432`).

**Agent Skill** — upstream `SKILL.md` installed project-locally at
repo-root `.agents/skills/sculta/SKILL.md` (`name: sculta` verified);
OpenCode detected it as a new skill immediately.

Direct stdio probe of `sculta-mcp` lists all 4 tools:
`eval`, `inspect`, `tx`, `export`.

## The scene — "morning-light espresso desk corner"

`scene.sculta` (Sculta-Pipe, metres, Z-up, front faces −Y):
**95 named parts, every one strict-watertight (`WT=ok NM=0 B=0`)**,
57 unique PBR materials in the GLB.

- **Room**: walnut plank floor, warm-plaster back wall + skirting,
  terracotta rug with cream border.
- **Desk**: beveled walnut top, steel frame, oak three-drawer cabinet
  with chrome bar-pull handles.
- **Espresso machine** (hero): brushed-steel body, black-glass panel,
  pressure gauge, amber power lights, group head, portafilter with
  angled bakelite handle, slotted drip tray, shot cup + saucer + crema
  surface + falling stream, steam wand + knurled gear knob, chrome
  milk pitcher, cup-warmer rails with two cups.
- **Desk life**: open laptop (emissive screen with UI bars, keyboard,
  trackpad), architect lamp (articulated arm, warm emissive bulb),
  mustard mug with coffee, transmissive water glass, phone with lit
  screen, croissant on a plate, book stack with page blocks,
  notebook + pen, succulent.
- **Furniture/plant**: bouclé chair, round side table with teal vase
  and dried stems, large terracotta floor plant (5-cluster canopy).
- **Wall**: daylight window with muntins, two framed abstract prints
  (sun disc / arch), wall clock with hands at ~10:10, floating shelf
  with upright books and a potted succulent.

Verification queries baked into the script:
`section(desk_top, 0.75)` → 1 loop, area 2.28 m²;
`clearance(espresso_body, laptop_base)` → 0.345 m clear.

### Exports (`output/`)

| File | Content |
|---|---|
| `scene.glb` | 95 nodes, 83 meshes, 57 unique materials incl. `KHR_materials_transmission` glass (0.88) / water (0.75) and emissives |
| `scene.step` (14 MB), `scene.3mf`, `scene.obj`, `scene.stl` | same 95-part scene, mechanical/print formats |
| `scene.png` | 4-view studio render (front/right/top/iso) |
| `scene-iso.png` | 1600×1600 ISO hero render (above) |
| `scene.svg` | engineering blueprint drawing |
| `eval-*.log`, `lint.json` | full strict-eval and lint logs |

Rebuild everything:

```bash
sculta eval --strict --scene \
  --out sculta-scene/output/scene.glb \
  --render sculta-scene/output/scene.png \
  --draw sculta-scene/output/scene.svg --size 1024 \
  sculta-scene/scene.sculta
sculta eval --strict --scene --render sculta-scene/output/scene-iso.png \
  --view iso --size 1600 sculta-scene/scene.sculta
# plus .step/.3mf/.obj/.stl by repeating with --out scene.<fmt>
```

### Honest lint notes

`sculta lint` reports 0 errors but warn-level craftsmanship notes, all
by design for an assembled scene: multi-shell parts that are naturally
several solids (floor planks, drawer fronts, screen-UI bars, stem
heads), mounted joints that interpenetrate slightly (handles screwed
into fronts, branches into foliage, pen resting on notebook), and the
5 mm rug-border inlay flagged thin/extreme-aspect. No `--no-strict`
was ever used; every part passes the strict watertight invariant.
Note the studio preview renders transmissive glass as frosted grey —
the GLB carries true transmission for Blender/web renderers.

## Iteration notes (visual QA loop)

Rendered v1 → v2 → v3 and inspected each PNG: tightened the room so
the desk dominates, lowered/offset the chair so it no longer blocks
the laptop, re-seated the lamp shade onto its arm joint (it floated in
v1), fixed clock hands rotating on the wrong axis, de-duplicated two
material names, and fixed centred-cone/pipe parts (glass, succulent
pots) that were half-sunk into surfaces.
