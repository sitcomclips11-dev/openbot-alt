# Research: OpenBot bot visualisation + oc-android dictation animation

Sources (local clones only):

- **A** `/tmp/opencode/refs/openbot` — OpenBot desktop (SolidJS/Electron). Bot face is the
  external package `@norbert_bodziony/bloub@0.7.0` ("Bloub" / "Blobatar"). The package is
  **not vendored** (`node_modules` absent), but its minified `BloubBot` chunk is embedded in
  `patches/@norbert_bodziony%2Fbloub@0.7.0.patch` (lines 5 and 8 — same chunk before/after a
  lazy-face-table refactor). All Bloub numbers below were decoded from that chunk; names in
  comments are reconstructed. `PlushBot` (`bloub/plush`) internals are **not** in the repo —
  only its usage in `AgentAvatar.tsx` (see A.3, flagged unverified).
- **B** `/tmp/opencode/refs/oc-android` — `anomalyco/opencode-android` (dev), Compose.
  Dictation animation lives in `feature/session/.../DictationViews.kt` + the AGSL dot-scope
  renderer in `feature/voice`.

Spring convention is identical in both repos, which makes translation trivial:
`ω = 2π/response`, `ζ = dampingFraction`, Compose `spring(stiffness = ω², dampingRatio = ζ)`,
Android-local `bounce = 1 − ζ`. OpenBot's `springProgress` (A.5) is the analytic solution.

---

# A. OpenBot — bot / agent visualisation

## A.1 File map

| File | What |
|---|---|
| `packages/ui/src/features/agents/AgentAvatar.tsx` | The avatar component: mood/activity/hover logic, fps, frozen poses |
| `packages/ui/src/bloub-avatar.tsx` | Re-exports + `createStaticAvatarSvg` (mounts `BloubBot size=100 frozenAt=0`, clones SVG) |
| `packages/brand/src/bloub-avatar.ts` | Seed → {shape, color, expression}; hue/preset palettes; plush-vs-flat seed styles |
| `packages/brand/src/bloub-avatar-motion.ts` | `AvatarMood` → presentation table (state/expression/rings/breathe) |
| `packages/ui/src/features/agents/agent-avatar-mood.ts` | Per-agent mood computed from turns/queues/prompts |
| `patches/@norbert_bodziony%2Fbloub@0.7.0.patch` | **The whole `BloubBot` renderer, minified** (shapes, expressions, poses, blink, wander) |
| `packages/ui/src/server-plush-logo.tsx` + `assets/plush/server/*.webp` | Raster plush server logos, canvas-tinted via `tintRamp` |
| `packages/ui/src/styles/primitives.css:2097-2314` | Separate CSS mascot `ui-plush-*` used by `PlushLoader` (loaders) |
| `packages/ui/src/dynamic-island.tsx` (1169 lines) | Notch/island shell: silhouette, shoulders, hover, spring resize |
| `packages/ui/src/features/dynamic-island/OpenBotDynamicIsland.tsx` | Island content: compact leading/trailing, expanded panels per presentation mode |
| `packages/ui/src/features/dynamic-island/dynamic-island.css` | Island geometry CSS vars |
| `packages/ui/src/features/dynamic-island/dynamic-island-surface.css` | Island surface: avatars 20px, badges, greeting emoji, rows |
| `packages/ui/src/features/dynamic-island/openbot-dynamic-island-motion.ts` | Mode-swap animation |
| `packages/ui/src/features/dynamic-island/idle-greeting-motion.ts` | Idle emoji flip-card motions |
| `packages/ui/src/spring-motion.ts` | `springProgress`, `ISLAND_OPEN/CLOSE/CONTENT`, `EASE_OUT` |
| `packages/ui/src/morph-pill.tsx` | `MorphPill` ("bud" pill 64×22) + `contentIn` |
| `packages/ui/src/liquid.tsx` | Physics springs (stiffness/damping) + goo filter + `stagedCurve` |
| `packages/ui/src/features/agent-dock/{AgentDock.tsx,agent-dock.css,agent-dock-motion.ts}` | **Side floating dock** (right-edge liquid panel) |
| `packages/contracts/src/ipc-dynamic-island.ts` | Island presentation types, prefs, size limits |
| `packages/team-client/src/dynamic-island-{presentation,coordinator}.ts` | Mode priority + presentation building |
| `src/main/dynamic-island-window.ts`, `src/main/main-window.ts:789` | Electron floating island window (614×380, panel/toolbar, transparent) |
| `src/main/agent-dock-window.ts`, `main-window.ts:829` | Electron floating dock window (502×640) |
| `src/main/background-tray.ts` | System tray = Electron `Tray` icon + menu only (no face/blob visualisation) |
| `packages/brand/src/tokens.css` | `--openbot-bg-notch:#000`, island badge colours, durations |

## A.2 The BloubBot renderer (flat) — SVG paths, no WebGL/Three.js, no CSS gradients

`BloubBot` renders one `<svg viewBox="-158 -158 316 316">` (width/height = `size` prop;
OpenBot always passes `size={100}`) containing, in order:

1. `<defs>`: a `<mask id="bot-mask-*">` = body path (white) + eye paths (black holes) +
   optional notch hole (black circle).
2. Body: `<rect x=-158 y=-158 w=316 h=316 fill=<color>>` masked by (1) — i.e. **the body is a
   colour-filled rect clipped to the silhouette; the eyes are transparent cut-outs** showing
   whatever is behind the avatar (in layer mode the underlay is `paper`, default `#f9f9f9`).
3. Dots (`<circle>`/`<path>`, fill = body colour, or `mix(paper, colour, depth)` when a
   `depth` is set), rainbow **arc strokes** with 3-stop linear gradients (front half drawn
   after the body, back half before), and the notify dot (fill `#2496e8`).

Internal sample space is always **±100 units** (`new Pt(100, …)`); the 316-unit viewBox means
the body (radius ≈100) occupies ≈63% of the box width (diameter ≈63px in a 100px box).
OpenBot wraps plush in `transform: scale(1.15)` (≈72px). Eyes: stadium/rounded-rect path
`M-x -y+r A r r … Z` with corner radius `min(w,h)/2`, centred at 0,0, then a 2D affine
`matrix(a, b·open, c, d·open, x, y)` from a fake-3D projection (§A.2.4), fill black in the mask.

### A.2.1 Body shapes — 64 radii, Catmull-Rom smoothed

Body path: 64 points `p[i] = radii[i]·(cos θᵢ, sin θᵢ)` (θᵢ = i·2π/64, rotated by `rot`,
scaled `sx/sy`, offset `cx/cy`, ×100), joined with Catmull-Rom cubics, tension 1/6:
control points `p[i] + (p[i+1]−p[i−1])/6` etc., coordinates rounded to 2dp. Shape morphs
interpolate the 64 radii (shortest-arc rotation lerp), `easeOutQuint`, **0.45 s**.

| id | radii construction |
|---|---|
| `cercle` | all 1.0 |
| `galet` (pebble) | `1 + .075·cos(2θ+.5) + .035·cos(3θ+2.1)`, normalised ×1.02 |
| `squircle` | superellipse `(‖cos‖^4.2+‖sin‖^4.2)^(−1/4.2)`, ×1.15 |
| `capsule` | stadium: distance-from-origin to two circles r=.62 centred y=±.42 (vertical capsule) |
| `triangle` | rounded 3-gon, R=1.12, corner .34, rot −90° |
| `hexagone` | rounded 6-gon, R=1.04, corner .26, rot 0° |
| `nuage` (cloud) | union of circles (−.44,.2,.54), (.46,.2,.5), (.02,.3,.6), (−.24,−.3,.48), (.3,−.24,.44), ×1.02 |
| `goutte` (drop) | teardrop arcs (2 circles), ×1.04 — **excluded by OpenBot** (`SupportedAvatarSilhouetteId = Exclude<ShapeId,"goutte">`) |
| `carre` | rounded 4-gon, R=1.2, corner .24, rot 45° |
| `losange` | rounded 4-gon, R=1.14, corner .3, rot −90° |
| `pentagone` | rounded 5-gon, R=1.08, corner .28, rot −90° |
| `fantome` (ghost) | max(circle(0,−.12,.8), rect[−.8,−.12,.8,.62], 3 bobble circles on arc), ×1.1 |
| `meduse` (jellyfish) | max(top semicircle, rect[−.9,0,.9,.3], 6 tentacle circles), ×1.1 |
| `poulpe` (octopus) | max(circle(0,−.18,.78), rect[−.66,−.1,.66,.5], 4 circles), ×1.1 |

OpenBot seeds pick from `cercle, galet, squircle, capsule, triangle, hexagone, nuage, goutte→replaced, carre, losange, pentagone` by FNV-1a hash (`stableIndex(seed+":shape")`); the named
`fantome/meduse/poulpe` are only reachable via seed pattern `:<name>:` and visually seeded by
lookalikes (`fantome→squircle, meduse→galet, poulpe→nuage`).

### A.2.2 Colours (Bloub `COLOR_BY_ID`)

`encre #0a0a0c`, `brun #8b5e3c`, `rouge #e8483f`, `orange #f08a24`, `ambre #f0b429`,
`vert #3ecf8e`, `turquoise #2fbfa0`, `bleu #3b93f0`, `violet #8b5cf6`, `rose #e152b0`,
`gris #a3a3a3`, `creme #f1efe9`. Default colour `encre`; unknown → `#0a0a0c`.
Automatic (hue=null): pick from `[rouge, orange, ambre, vert, turquoise, bleu, violet, rose]`
by `stableIndex(seed+":color")`.
OpenBot hue presets (`brand/bloub-avatar.ts`): 0=rouge, 30=orange, 55=ambre, **100=`#8ece34`**,
150=vert, 185=turquoise, 215=bleu, **245=`#5d67ee`**, 280=violet, 320=rose; colour presets
pink `#f27ba5`, sky `#38bdf8`, navy `#34479c`, wine `#a8324e`, brown `#8b5e3c`, sand `#d6b98c`, grey `#a3a3a3`.

### A.2.3 Expressions (face = gaze yaw/pitch/roll°, eye split°, eyes[w,h,tilt°,open])

Default `neutre`: gaze {28.49, 28.62, −13}, split 15.46, eyes [.186,.412]×2 (w/h are fractions
of the 100-unit sample space → 18.6×41.2 units before projection).

| id | gaze yaw/pitch/roll | split | eyes (L, R) |
|---|---|---|---|
| attentif | 4/5/−4 | 16 | (.21,.44,±0) |
| surpris | 3/−3/0 | 19 | (.45,.47) |
| excite | 6/−14/0 | 19.5 | (.40,.56,−10°) |
| heureux | 5/9/0 | 17 | (.27,.17,+14°) |
| hilare | 4/14/0 | 18 | (.34,.13,+20°) |
| colere | 3/7/0 | 17 | (.34,.15,+30°) |
| triste | 3/−13/0 | 16 | (.22,.40,−28°) |
| effraye | 2/−20/0 | 20.5 | (.40,.60) |
| mefiant | 12/6/−6 | 16 | (.21,.40), (.22,.15) |
| confus | −14/3/8 | 16.5 | (.20,.44,−18°), (.28,.17,+14°) |
| curieux | 16/−9/−15 | 16.5 | (.24,.46,−8°), (.20,.38,−8°) |
| fier | 5/17/0 | 17 | (.30,.15,+18°) |
| timide | −19/−14/−7 | 14 | (.17,.30) |
| blase | −22/2/0 | 16 | (.30,.12) |
| somnolent | 6/−9/−3 | 16 | (.20,.42, open .42) |

Eye open is floored: `open' = .06 + .94·clamp(open)` (never fully closes except blink zeroes it).

### A.2.4 Fake-3D eye placement (`ve()`)

Basis vectors: start from identity, rotate (yaw about Y), then (pitch about X), then (roll
about Z) — order matters. Eye centres = basis applied at ±`split`° (rotate the x-axis vector by
±split around Z in view space), projected orthographically, then pulled onto the body surface:
radius at that angle from the shape's 64 radii (linear interp, minus `sil.rot`), times 100.
The eye's affine = the projected basis (with tilt rotation composed), Y-axis scaled by `open`.
Eyes with depth ≤ .02 are skipped; alpha fades in over depth 0→.12. A per-(shape,state,expression)
**calibration offset** (`Dt` table, computed by scanning ±7.1° yaw / ±5.5° pitch gaze jitters and
12-direction radial search with 8-step bisection) shifts the whole face so eyes stay inside the
silhouette — recreations can skip this and accept rare clipping, or clamp eye centres to
0.8×surface radius.

### A.2.5 Poses/states (Bloub `POSES`) — duration s, morph-in s

| state | dur | morph | pose |
|---|---|---|---|
| idle | 2.4 | .45 | base face+body |
| thinking | 2.6 | .4 | body shrinks to circle r=.165 at cx=−.013; eyes off; 2 side dots x=−.557/.532 pulse r=.165·(1+.25·p), opacity .55+.45p, entrance easeOutCubic(t/.3); pulse p = raised-cosine over 1.5 s cycle per dot (phase .5 s apart) |
| wink | 1.6 | .3 | gaze (−5.37,4.55,6.7), split 16.25, eyes (.236,.464) / (.447,.089) |
| wide | 1.8 | .55 | gaze (6.92,−21.96,11.6), split 18.43, eyes (.356,.875) |
| alert | 2.4 (min 2) | .45 | vertical capsule tilted 17.7°, slides x: easeInOutCubic(t/1.5)·.82−.087 then settles; one `!` dot (path) above; bob sin(2π·2.5t)·.005 |
| notify | 2.2 | .5 | eyes (.505,.498), split 18.89; bump: scale 1+(1.14−1)·sin(π·min(t/.45,1))·(1−.35t′); blue dot `#2496e8` at angle −42°, dist 1.003, r=.15·bump, notch ring r+.054 |
| exclaim | 2.0 | .45 | egg-drop silhouette (`G(0,−.505,.132 / 0,.13,.075)`, cy=−.1875), dot at (−.012,.526) r=.113, no eyes |
| sleep | 2.4 | .5 | circle r=.1585, cy=.11+sin(2πt/.6)·.19 (fast bob), no eyes |
| egg | 1.8 | .4 | egg silhouette (64 baked radii), gaze (19.97,26.01,−17.1), split 11.07, eyes (.164,.385) |
| hexagon | 1.6 | .4 | hexagon silhouette (64 baked radii), gaze (23.11,24.42,−13.3), split 13.37, eyes (.177,.411) |
| play | 2.0 | .5 | triangle silhouette; 4 rainbow arcs sweep cx .45→.03 over t, opacity ramp in .35 s / out from 1.7 s |
| orbit | 3.4 (min 2.5) | .6 | triangle spins −1.25 turns (easeInOutCubic over .35 s), morphs to circle between 1.6–2.5 s; gaze yaw += sin(6.5t)·65°·(1−r); 6 rainbow ring arcs fade in staggered .13 s |
| swirl | 1.3 (min 1.3) | .3 | base face + 3 rainbow arcs (first 3 ring seeds), opacity in .14 s, out after .88 s |
| burst | 2.6 (min 2.4) | .4 | shrink to .166 (easeOutQuint/.7 s), expand back 1.7–2.4 s, eyes fade in 1.85 s; 5 dots spiral out (ρ .58–.76 × .75^(10i), +100°/s, r .04→.068, life .62 s), drawn **behind** body |
| comet | 2.4 (min 2.4) | .45 | shrink to .129 (easeOutQuint/.55 s), cy bob sin(π·clamp(t/1.7))·.035, eyes in at 2.0 s; 4 comet-tail arcs |

Cycle defaults (`ct` speeds): idle 1, thinking 1.1, wink .8, wide .8, alert .75, notify .9,
exclaim .8, sleep .45, egg .8, hexagon .8, play .9, orbit 1.2, swirl .5, burst .45, comet 1.15;
block durations clamp 0.1–10 s, min = pose `minDuration`. State morphs blend poses with
`easeOutQuint` (dots/arcs cross-fade, `notif` switches at p=.5).

Rainbow arcs (`te()`): 65 points along an ellipse arc (sweep .34–.85 turn), split front/back by
sign of z, stroke width seed-dependent (.05–.095 × scale), stroke = linearGradient with 3 stops
HSL(hue, s=.55, l=.62), HSL(hue+span/2), HSL(hue+span). Ring seeds: 6, a=1.3–1.4, speed 3–3.7
rev/s… (phase advances `speed·2π·t`).

### A.2.6 Ambient life: wander / blink / breath / follow

Noise `C(t,T,p) = .55·sin(2πt/T+p) + .3·sin(4πt/T+1.7p+1.1) + .15·sin(6πt/T+2.3p+2.4)`:

- `dYaw = (C(t,11.3,.4)·5.5 + C(t,3.7,2.1)·1.6)·wander`, `dPitch = (C(t,9.1,1.3)·4.2 + C(t,4.3,.7)·1.3)`,
  `dRoll = C(t,13.7,3.2)·2.2` (degrees; wander=0 when eyes hidden or pointer-follow active)
- `driftX = C(t,7.9,1.9)·.006`, `driftY = C(t,5.3,.3)·.007` (×100 units → ±0.6/0.7 units)
- breath: `sy *= 1 + sin(2πt/3.4)·.005`
- **Blink**: seeded RNG (mulberry-style, seed 24301): first at 1.4 s, gap `1.9 + rng·2.7` s,
  18% chance of a double-blink +.24 s. Lid curve over **0.18 s**: close in first 45%
  (81 ms), reopen 55% (99 ms). Plus a triangular blink on pose entry for `blinkIn` poses
  (idle/wink/wide/notify/egg/hexagon/play/swirl), duration .2 s.
- Look morph (pointer follow/expression gaze blend): **0.24 s easeOutQuint** per retarget;
  follow mode retargets every frame with 1/60 s.
- Pointer follow (`Rt`): `yaw = −26 + nx·16`, `pitch = 10 − ny·13` (nx,ny ∈ [−1,1] across
  window), `mix = tour`, `spin = 360·(1−tour)`, wander off. Tour-in: spin 360° over **1.5 s**
  easeInOutCubic, settle window 1.1 s.
- Auto-pause `quiet()`: stops scheduling frames when past morph/blink windows and lid fully
  open. Eye hysteresis: unchanged eye matrices within `(316/displayPx)·(1/32)` px are kept.

## A.3 PlushBot (`@norbert_bodziony/bloub/plush`) — what is verifiable

Not in the repo (only `dist` patch for the flat chunk). From usage (`AgentAvatar.tsx`):
same props as flat (`size=100, shape, color, expression, state, fps, paused, autoPause,
initialPhase, follow, eyeScale, frozenAt`) plus `transition="pop"` default and
`style="transform: scale(1.15)"`. Plush states used: `idle, thinking, notify, failed, asleep,
wink, wide`. It is the "3D-looking" variant (the flat one is the loser in `avatarStyleForSeed`:
seed ending `:<n>` after `:flat:` segment → flat; otherwise plush; default seed = agentId for
plush). Corroborating evidence for its look: `ServerPlushLogo` uses **pre-rendered grey plush
WebP bodies** (10 shapes in `assets/plush/server/shape/`, 8 colour pictures) retinted per-pixel
through `tintRamp(hex)` — `ramp[grey*3..]` — i.e. plush shading is baked luminance, tinted.
**Treat PlushBot internals as unknown**; recreate A.2 and add radial shading/highlight yourself.

## A.4 AgentAvatar wrapper (the state machine you actually drive)

Mood priority (`agent-avatar-mood.ts`): `failed` > `waiting` (pending approval/prompt) >
`working` (active turn or queue) > `responded` (recent reply) > `idle`. (`connecting`,
`asleep` exist in the type but are only set by callers directly.)

Mood → plush (state, expression, busy) / flat (shape-safe state, expression, rings, breathe):

| mood | plush state | plush expr | flat state | flat expr | rings | breathe |
|---|---|---|---|---|---|---|
| idle | idle | null (seed expr) | idle | null→seed | – | 0 |
| working | thinking | attentif | idle | attentif | ✓ | .03 |
| connecting | thinking | attentif | swirl | attentif | ✓ | 0 |
| waiting | notify | curieux | idle | curieux | – | 0 |
| failed | failed | null | idle | triste | – | 0 |
| responded | idle | heureux | idle | heureux | – | 0 |
| asleep | asleep | null | idle | somnolent | – | 0 |

(`brand/bloub-avatar-motion.ts`; shape-safe states = idle/wink/wide/notify/swirl.)

Activity overrides while working (held ≥1400 ms each, `ACTIVITY_MOODS`):
searching→idle/curieux, browsing→**wide**/null, reading→idle/attentif, running→idle/excite,
editing→idle/fier, delegating→**wink**/null, working→idle/attentif, reviewing→thinking/attentif.
With `workingFaces`, expressions cycle randomly (≠ current) every **700–3200 ms** instead.
Hover (idle mood only, no explicit shape/expression, not reduced-motion): random non-repeating
face from [wink, surpris, excite, attentif, curieux], re-rolled on each enter.

Rendering rules:

- `motion` prop: `"hover"` (default; animates on interact/busy/follow), `"always"` (animates
  when document focused), `"idle"` (static unless busy). FPS: **80** interactive/follow,
  **30** background. `autoPause` on.
- `initialPhase` = FNV-1a(seed) mapped to [0, 1.4) seconds — desynchronises a crowd of bots.
- Reduced motion (`prefers-reduced-motion` or `documentStillFaces()`): frozen frame
  `frozenAt = POSES[state∈{wink,wide,notify} ? state : idle]` (flat: `POSES[flatState]`).
- Custom photo `avatarUrl` wins; busy photos get `--agent-avatar-breathe: 0.03` (the CSS
  consuming `--agent-avatar-breathe`/`--agent-avatar-optical-offset` is not in
  `packages/ui` — the var is set from TSX only; optical offset convention everywhere is
  `calc(size * -0.14)` ≈ shift face up 14% of container).
- Sizes are caller-driven (container px, svg fills): Dynamic Island compact **20px**,
  island expanded row **32px**, AgentDock seat **40px** (in 44px button), dock chat **34px**,
  sidebar rows ~20–32px, settings **62px**. Island avatar has `border:1px solid #000; border-radius:pill`.

### CSS plush mascot (loaders, `primitives.css` `.ui-plush-*`) — separate, simpler

Image-based mascot (`--ui-plush-size`), eyes overlaid at `transform-origin: 35.6% 48.1%` /
`64.4% 48.1%`. Keyframes (all `prefers-reduced-motion: no-preference` only):
breathe 3.2s ease-in-out (delay 600ms): scale(1)→scale(1.012,.978) at 50%;
blink 5.2s ease-in-out delay 1.8s: scaleY(1) until 93%, scaleY(.1) at 96%;
look 6s: translate(0,0) → (−look,.2look) at 34–50% → (+look,−.3look) 58–78% (look = size·.035);
loader follow 1.2s: (−.9,.6)→(0,.6)→(.9,.6)→(−.9,.6) (×look);
wink 600ms: scaleY(.1) at 30–60% (left eye); squint 220ms forwards: translateY(−1.5%) scaleY(.35);
wide face: eyes scale 1.18; pop-in 520ms from scale(.6)/opacity 0;
balls: 1.2s bounce (translateY −110% scale(.95,1.06) at 22%, squash scale(1.14,.84) at 42%),
delays 700/850/1000ms; ball size = size·.24 (stack layout ·.2), gap size·.08.

## A.5 Dynamic Island (notch / pill / floating window)

One transparent Electron `BrowserWindow` per display (`src/main/main-window.ts:789`):
frameless, always-on-top, `type:"panel"` (macOS) / `"toolbar"`/X11 splash-dock, no shadow,
614×380 at top-centre of the display (work-area, or full screen for macOS panels), compact
window height 50 + 18 hover room, collapse settle 700 ms. MacBook notch auto-detected only on
darwin internal displays matching aspect 1512×982 (±1%): notch = 185×32 scaled by
`displayWidth/1512` (min 16×32). Renderer URL carries `surface=dynamic-island`,
`notch-width/height`. AgentDock has its own 502×640 window (§A.7).

### Geometry (CSS px, `dynamic-island.css`)

Defaults: `--notch-width:192`, `--notch-height:32`, `--compact-width:268`,
`--expanded-width:420`, hover growth **+32w/+8h**, hit top/bottom 6px, retention +24 inline /
+6 bottom, `--shoulder-size:6` (compact) → **19** (expanded), bottom radius **14** → **24**,
external (island) radius **16** → **24**. Panel-wide modes (≠idle/working): expanded 590
(notch) / 552 (island). External compact width 212. Ear track (content each side of notch)
= **38px** → default compact width = notchWidth + 76. Size prefs: widthPercent 20–130 step 5
(default 100), heightPercent 75–125 step 5 (compact height = notchHeight·pct, never < notch).

Silhouette (all fill `--openbot-bg-notch = #000`, text `#fff`/`#dcdcdc`):
body = rect inset-inline by shoulder-size, square top corners, bottom radius var,
`box-shadow: inset 0 -1px 0 ring`; shoulders = two SVGs `viewBox="0 0 1 1"` stretched to the
shoulder box: leading `M 0 0 Q 1 0 1 1 L 1 0 Z`, trailing `M 1 0 Q 0 0 0 1 L 0 0 Z`
(quarter-concave fillets that mate the pill to the notch edges). External island: no shoulders,
full pill radius. Expanded/hovered: `filter: drop-shadow(0 0 10px rgba(0,0,0,.6))`.
Panel padding: 14px `(shoulder+20)` 20px (external 20px sides); working panel bottom 14px.

Compact bar: grid `[1fr auto 1fr]` — leading ear (right-aligned, pad-right 6px; status mode:
left-aligned pad-left 12px), notch safe zone (192×32, transparent), trailing ear.
Status-compact measured geometry (`OpenBotDynamicIsland.tsx`): base width notch 412 /
island 280; minima 360 / 212; avatar 20, overlap −6, name gap 6, edge padding 12;
badge font 13px/600 + 32px chrome; name font 11px/600 max 72 (notch) / 96 (island);
working stack: up to 3 avatars 20px overlapping −6px (+name only if exactly 1);
expanded working rows 32px avatars, stack elements fly to translate(−14,28.75) /
(−28,57.5) for items 2/3. Badges: working=success-light+spinner (icon colour on
`rgba(49,207,118,.12)`), message=info-light `#91c8ff` on `rgba(116,185,255,.16)`,
question=info-light `#8bdee8` on `rgba(107,199,217,.16)`, approval=warning-light on
`rgba(255,148,18,.18)`, takeover=accent-soft, failed=destructive-light.

### Motion

Springs (`dynamic-island.tsx`): **open** response .42 ζ1.0 (k=223.8), **close** .45 ζ1.0
(k=194.9), **content** .34 ζ.88 (k=341.5), **hover** .5/1.2=.4167 ζ.7 (k=227.4); shared
`spring-motion.ts`: ISLAND_OPEN .5/ζ.8 (k=157.9), ISLAND_CLOSE .45/1, ISLAND_CONTENT .34/.88.
All sampled to 32 keyframes over exactly `response` seconds, normalised to end at 1
(`springKeyframes`). Behaviour:

- Hover (pointer fine only): grow +32/+8 on hover spring; ears' inner content scales
  (OpenBot: leading ×1.22, trailing ×1.08, outward ±10px, Y+4) over 450 ms
  `cubic-bezier(.22,1,.36,1)`. Badge modes: hover **expands** after **300 ms** delay,
  collapses **100 ms** after leave; click toggles (badge modes: click disabled).
- Content in: delay 90 ms, blur 4px→0 over 460 ms (open) / 450 ms (close), opacity via
  spring progress; exit 280 ms (fade done by 45%); layout stays expanded 90 ms after close
  starts, panel unmounts at 540 ms. Compact-resize blur = `0.4px·compactMotion`
  (compactMotion = EMA-ish resize velocity, full at 120px distance, settles 700 ms);
  logo squints (`eye-squint = 1−.45·motion`), scales `1−.03·motion`, greeting opacity `1−.1·motion`.
- Mode swap (`openbot-dynamic-island-motion.ts`): outgoing 160 ms fade+scale→.985+blur 4→0;
  incoming critically-damped spring (response 1, 24 samples) 420 ms expanded / 450 ms
  contracting / 240 ms static; incoming from scale .965; spatial FLIP offsets between
  leading/trailing anchors when geometry changes; reduced motion 120 ms opacity only.
- Shared elements: leading avatar flies compact→expanded (working: notch (29,52)×1.6,
  island (−52,52)×1.6; question/message…: notch (−54.5,49.5)×1.75, island (−115,51)×1.9),
  trailing badge (notch (33.75,49.5)×1.08, island (124,51)×1.08), all on the 420/450 ms surface spring.
- Question step swap: exit 200 ms, enter 320 ms, blur 6, midpoint opacity .55; progress
  digit roll 300 ms blur 2.
- Idle greeting (trailing ear, hover only): emoji cycle 👋😊🙌✨ every **8 s** (back faces
  🫶😄👏/none), 3D card `perspective:60px`, delay 350 ms. Wave 3.5 s (turn spring .62/.7 at
  820+2600 ms; hand rotate 20°·sin(2π·2.4t)·e^(−2.2t)·√sin(πt/820), origin 70% 80%);
  smile 3.3 s (spring .6/.8, hops −1.5px/−1px 650 ms); cheer 2.7 s (spring .62/.65, claps at
  700/1000 ms, crouch .8px/160ms, pop 1.1×); sparkles 7 s (3 masked 4-point stars
  `M60 7.9Q70.3 36 94.2 48Q70.3 60 60 88.1Q49.7 60 25.8 48Q49.7 36 60 7.9Z` etc.,
  delays 0/260/520 ms, periods 1700/2080/2460 ms). During turns: edge blur 1.2px + speed blur
  .75px/(°/ms) capped .4 (total ≤1.4px), edge fade .5, shade .3, scale dip .07.
  On settle, greeting pops: 600 ms with the CSS `linear()` overshoot curve (peak 1.517 @20.8%).
- Presentation priority (`team-client`): question 0 < approval 1 < takeover 2 < failed 3 <
  working 4 < message 5 < idle 6.

### MorphPill (`morph-pill.tsx`) — the generic "bud" pill

Closed bud **64×22**, rises from `travel()` px below its resting spot (distance to offsetParent
bottom + 22) while expanding width/height on ISLAND_OPEN (.5/ζ.8); content enters at 30% delay
via `contentIn` (ISLAND_CONTENT .34/ζ.88: opacity = clamp(p·1.5), blur 4·(1−p)px, scale .96→1).
Close reverses on ISLAND_CLOSE (.45/ζ1): face out in 35% (blur 4, scale .96, EASE_OUT
`cubic-bezier(.23,1,.32,1)`), shell sinks after 40%. ResizeObserver-driven width with
open/close spring chosen by direction. Reduced motion: 150 ms fade.

## A.6 AgentDock — the side floating panel (not a tray)

Fixed to the screen edge (`top:50%; right:0; translateY(-50%)`, mirrored for left), tucked
off-edge by `--agent-dock-tuck` (TUCK_DISTANCE **96px**). Own transparent window 502×640.

Geometry (`agent-dock-motion.ts`): seat 44, pad 10 → dock width **64**; panel **380×560 r24**,
gap 18; stage width 462; liquid canvas 562×640 (`LIQUID_PAD 40`). Seat pitch 54 (44+10 gap),
max 8 seats visible (454px). The dock silhouette is a liquid-glass path: profile from
frame edge (x↦84.8 units, 5px from stage edge) through cubic runs
(84.8,15)(70,30)(54,30) / (36,30)(24,34.5)(19,38) / (11,43.5)(2,54)(0,64) with 30px bend,
mirrored top/bottom; handle arc centre (49.6,80.5) r34.3 stroke 4 (hover 5.5/−2px, drag 6/−3px).
Opening a seat grows a **neck** (waist 10·size, reach 30·size, bend = gap·.3) joining panel
to dock — classic gooey liquid merge, reinforced by SVG filter `feGaussianBlur σ9` +
`feColorMatrix α' = 24α − 11` (`liquid.tsx` GooFilter).

Physics springs are raw stiffness/damping (semi-implicit Euler, 4 substeps, dt≤1/30):
SOFT 170/19, SNAPPY 320/24, WOBBLY 210/13, LIQUID_OPEN 190/19, LIQUID_CLOSE 280/33,
dock stretch-follow 300/30, tuck 260/22. Stretch ≤14px (`9px` per unit velocity), tuck 96px.
Seat buttons: hover scale 1.06, active .92, open 1.12, dragging 1.12; avatar 40px, optical
offset −5.6px. Panel chat swap: 340 ms from opacity 0/blur 4/translateY 8.
Fill colour = window frame (`--window-solid-frame` → `--openbot-bg-frame`).

## A.7 Tray / floating windows summary

- **Tray** (`background-tray.ts`): Electron `Tray` with a static menu-bar icon (18px-ish,
  template image), tooltip, click→open app, context menu (Open/Quit + computer-use sessions).
  No animated face/blob.
- **Floating windows**: island panel window (614×380, §A.5) and AgentDock window (502×640),
  both transparent, frameless, always-on-top, `panel`/`toolbar`, click-through outside their
  shapes (pointer-forwarding gate; X11 input-shape).

---

# B. oc-android — dictation / transcription animation

## B.1 File map

| File | What |
|---|---|
| `feature/session/.../DictationViews.kt` | **The animation**: `DictationScopeBar`, `DictationHoldLayer`, `DictationBarPresence`, `DictationBarPose`, `DictationLevelFollower` |
| `feature/session/.../SessionViewComposer.kt` | Mounts hold layer (l.1709) + bar (l.2092); guides timer 90 ms (l.939); Preparing row (l.2126) |
| `feature/session/.../SessionViewComposerControls.kt:414,562` | Mic button wears `micPressGesture`; `DictationTrailingControls` |
| `feature/session/.../SessionFeatureDictation.kt` | Session glue: press begin/release, Updated→draft/hold, stopped→send |
| `feature/session/.../SessionFeatureStateDictation.kt` | `showDictation`, `applyBarEdit`, hold retention |
| `feature/session/.../ComposerViews.kt:122,637` | `ComposerTunables`, `controlGlyphSwap`, `ComposerControlLabel` |
| `feature/composer/.../MicPressGesture.kt` | `Modifier.micPressGesture`, `MicPress`, `DictationHoldTracker`, `DictationDrag` |
| `feature/composer/.../DictationFeature.kt` | Reducer: phases Idle/Preparing/Recording/Finishing, Hold, actions, haptics |
| `feature/composer/.../LiveDictation.kt` | Actor: mic-first capture, warm model, transcript stream, finish timeout 10 s |
| `feature/composer/.../DictationClient.kt` | `DictationLevels` (RMS→dB map), `DictationInput`/`BufferConverter`, `SpeechSetup`, recogniser pipe |
| `feature/composer/.../DictationAudio.kt` | `DictationAudio` session holds, `LiveCapture` (AudioRecord), interruptions |
| `feature/composer/.../DictationRecordingService.kt` | Mic foreground service (notification id 4102, deferred 10 s) |
| `feature/voice/.../DotScopeView.kt` | `DotScopeView(mode=Dictation)`, pearl palette, renderer, quiet-frame skipping |
| `feature/voice/.../DotScopeSimulation.kt` | 240 Hz simulation: 2 traces, 16 bands, envelope/glow/kick springs |
| `feature/voice/.../DotScopeShaders.kt` | AGSL dot renderer (LED dots, bloom, glow lobes, window fade) |
| `core/motion/{MotionConstants,MotionRole,MotionPress,SpringSolver}.kt` | Motion vocabulary + tunables |

**Correction to the brief's mental picture:** there are **no waveform bars and no expanding
transcript bubble**. The "waveform" is an LED dot-matrix oscilloscope (`DotScopeView`); the
"expanding" element is the hold circle growing out of the mic (34dp → 68dp). Transcript text
never appears inside the bar — it streams into the composer draft (tap/TalkBack mode) or is
held invisibly in `Hold.text` until stop/send (press mode) — §B.6.

## B.2 Layout anatomy (all dp)

Composer control row height 56 (`ComposerTunables.barHeight`), corner radius 12, side margins
20 (8 with keyboard up), inner padding 6. Trailing face diameter 40 (mic button face 34),
glyphs: mic 22 (ink rise 1), send arrow 20, stop 24 in composer; targets ≥48.

**DictationScopeBar** (replaces the control row while recording; min height 48, centred on the
44dp row via +2dp offset): left→right = composer's own **×** (48 slot, still touchable) ·
the dot scope (fills the middle, outset 6dp past the bar on every side) · **Stop** ■ ·
4dp gap · **Send** ↑. Buttons are circles `min(34·fontScale, 44)dp`, glyphs: stop **12dp**
(fg `text`, bg `variant.surfaceStrong`), send **18dp** (fg `sendButtonForeground`, bg
`sendButtonBackground`); press ripple + `motionPress` scale .97; spinner 16dp/2dp stroke
replaces glyph while Finishing (stop) / Sending (send). Stop/Send reveal: scale .6→1 +
fade (`DictationLockedReveal`, microIn). Tap-guard: bar buttons ignore taps for **400 ms**
after locking (unless locked by sliding). Send mid-run becomes Steer-tap / long-press-menu
(Queue). Chevron-left 12dp guide at start+50dp fades with `guidesAlpha·(1−cancelProgress·.6)`.
Scope alpha = .28 when cancel armed, else `1 − cancelProgress·.35`. While merely *holding*
(not locked), the bar takes no touches (× beneath still works); locked, it swallows all
taps past the × so nothing falls through to the mic.

**DictationHoldLayer** (overlay above the composer surface, root-px coordinates):
- Held circle: `background = colors.text`, circle clip, diameter animates 34dp (×fontScale,
  cap 44) → **68dp** (`holdDiameter`) when guides show; mic glyph 18→**26dp** in `colors.canvas`.
  Scale = `circleScale·(1 + swell·0.1)` where swell follows the audio level (§B.4).
  On lock it shrinks to .8 fading out; on send-from-hold it shrinks to .5 **and rises −36dp**
  (`sentRise`, Motion.swap) — the circle "flies off with the message".
- Lock target: **38dp** (`targetDiameter`) circle, `surfaceStrong` bg, lock glyph 15dp
  (open→`secondaryText`, armed→`text` glyph on filled `text` circle, target scales 1.1× when
  armed). Position: `lockY = micCenter.y − 68/2 − 30 − 38/2` = mic centre **83dp up**.
- Chevron-up 12dp `secondaryText` at mic centre y − 34 − 15 = **49dp up**, alpha fades with lock progress.
- All guides alpha on microIn/microOut; circle follows finger (§B.3) via 0.18 s spring.

**Guides timing**: on press-down, visuals reset; a timer at **90 ms** sets `showsGuides=true`
(circle grows mic→68dp, lock target + chevrons fade in) — quick taps (<90 ms) lock before ever
showing them. `DictationBarPresence`: bar+layer fade/scale in place (scale from `swapScale`
.96), leaving fade via microOut stops touches/semantics, `onLeft` fires on fade completion.

## B.3 Gesture: hold maths (`MicPressGesture.kt`)

`Modifier.micPressGesture`: `pointerInput` from first down (**Initial** pass, first finger
only, uses the event's `uptimeMillis` as t=0 so the mic opens on touch-down). Parent-consumed
or cancelled → Interrupted. Disposal mid-press → Interrupted (exactly one ending callback).
Disabled while hands-free locked.

`DictationHoldTracker` (dp): progress_lock = max(0,−dy)/**56**, progress_cancel = max(0,−dx)/**96**.
A target **arms** at progress ≥1 while strictly leading the other; **stays armed** until
within **hysteresis 9dp** of its line or trailing the other by **dominanceMargin .15**.
Tap = unarmed ∧ duration < **0.3 s** ∧ maxTravel < **10dp** → locks hands-free.
Endings: Tap→lock, Release→(armed? commit lock/cancel : stop-and-send), Interrupted→lock
(words preserved, never a send). Direction weights for visuals: angle of (up,left) mapped
30°→60° smoothstep: lock weight 0 at ≤30° from horizontal… all-cancel at 0° (pure left),
all-lock at ≥60° (near pure up); zero vector → .5/.5.

Circle follow (`DictationBarPose.follow`, still applied under Reduce Motion):
`up = max(dy·0.3, −(56·0.3+4))` = clamp(dy·.3, ≥−20.8); `left = max(dx·.3, −(96·.42+6))` ≥−46.3;
then `x = min(4, left<0 ? left·w_cancel : left)`, `y = min(4, up<0 ? up·w_lock : up)` — i.e.
the circle leans ≤20.8dp up / ≤46.3dp left but is throttled to +4dp in the positive directions.
Lock/cancel progress shown to targets = `min(1, progress)·weight(direction)`.

## B.4 Animation specs (exact)

Motion vocabulary (`core/motion`): `MotionSpring(duration, bounce)` → ω=2π/duration,
ζ=1−bounce, stiffness ω². Tunable defaults:

| role | curve | used for |
|---|---|---|
| microIn | spring **0.26 s, bounce .15** (ζ.85, ω24.17, k≈584) | guides/circle/targets/buttons entering, glyph swap-in |
| microOut | spring **0.18 s, bounce 0** (ζ1, ω34.91, k≈1218) | guides/circle/bar leaving, glyph swap-out |
| layout | spring **0.34 s, bounce 0** (k≈342) | bar presence first-appear (Exit curve used), trailing diameter |
| swap | easeOut **0.22 s in / 0.14 s out**, CubicBezier(0,0,.58,1) | sent-rise (−36dp), colour blends |
| press | easeOut **0.10 s** in (microIn out), scale **.97** (dim .72 reduced) | button press feedback |
| reduced | easeInOut **0.20 s** CubicBezier(.42,0,.58,1) | everything under Reduce Motion |

Dictation-specific:

- Circle diameter 34→68dp: microIn (.26/.15). Circle alpha/scale-leave: microIn-enter /
  microOut-exit reversed per state. Locked-reveal buttons: microIn, scale .6→1.
- **Level swell** (`DictationLevelFollower`): per-frame exponential `v += (target−v)·min(1, dt·rate)`,
  rate **18/s rising, 6/s falling**, dt clamped .1 s; circle scale ×(1+swell·.1) → max +10%.
  Only while holding+guides+motion allowed.
- Follow X/Y: `MotionSpring(0.18)` ζ1 (k≈1218) via animateFloatAsState (0 under reduced).
- Glyph swap (`controlGlyphSwap`): arrow-up enters **slide-from-full-height** + fade
  (fadeIn delay 40 ms, dur .14 easeOut); other glyphs scaleIn from **.4**; exits: non-arrow
  scaleOut→.4, arrow→stop/spinner slideOut −1.5×height, arrow→other slideOut +1×height;
  all microOut (.18) + fadeOut .14; SizeTransform clip=false. Reduced: instant (tween 0).
- Trailing-control face morph: colour via swap (.22), diameter via layout (.34), plus a
  press pulse 1→.9 (easeOut .08 s)→1 (microIn) on symbol change.
- Preparing row (tap-to-dictate, not holding): spinner 14dp/2dp + “Preparing” footnote text,
  `secondaryText`, horizontal padding 14, gap 8 — no bar.
- Haptics: press-begin `tap`; arm/disarm `selection`/`threshold` (tick on arm); lock-by-tap
  `selection`; cancel `cancel`; stop/send tap `tap`; error `error`.

## B.5 The dot scope (the "waveform") — `DotScopeView`/`DotScopeSimulation`/`DotScopeShaders`

An **LED dot-matrix oscilloscope**: two braided sinusoidal traces (yours + agent's; in
dictation both follow your level, agent = user·**0.85**, both rendered in warm pearl) leaving
phosphor trails, over soft glow lobes behind the buttons. Not bars: grid pitch
`max(3px, round(3.5dp·density))`, odd row count ≥5, centred origin. Simulation fixed
**240 Hz** (`stepDuration=1/240`, beam raster every 2 steps = 120 Hz):

- Voice level smoothing: `level += (raw−level)(1−e^(−h/τ))`, τ=.035 s up / .095 s down.
- Reservoir/energy: `reservoir += (1.75·level² − reservoir/1.8)h`, `energy = 1−e^(−1.45·reservoir)`.
- Kick (onset pulse): spring ω=2π·1.3, ζ=.22, drive `15·rise + 2.2·level`.
- 16 bands: synth `level·(.55+.45·sin(j·.9 + 7t + sin(3.1t+j)))` when no real bands;
  band smoothing τ=.025/.14. Per-trace: 4 phase groups, speeds [.8,1.25,1.85,2.6]×τ·(0.6+1.1·min(1,env·1.6)),
  spatial freqs [3.3,5.7,9.1,13.7], base amps [.55,.42,.3,.2]; history ring 512×5 floats.
- Trace envelope: τ=.022/.15; amplitude spring ω=2π·6.5, ζ=.52. Glow follower τ=.045/.13 →
  glow spring ω=2π·3.6, ζ=.5; glowBody τ=.15/.7;
  `glow = min(1.15, .8·max(0,glowSpring−.25) + .04·max(−.5,kick) + .42·glowBody + .2·energy)·live`.
- Carrier: phase += h·τ·(.14+.22·max(energy)) — slow idle helix (2.2 cycles across, velocity
  430dp/s wave delay). Trace y = `half·tanh((helix + .7·half·spread)/half)·ends`, rest offset
  `(.55+.35·breath)·(.4+.6·live)`, breath = .5+.5·sin(2πt/5.5). Window insets (dictation:
  leading/trailing from the bar, default 50) ease with k=min(1, dt·12); ends flatten over 46dp.
- Raster: 3 subsamples/column; head decay τ=.15 s, tail τ=.6 s (tail ×.55), dwell .55,
  beam-speed lingering `1/√((1+v/22)(1+.22·slope²))`. Field per dot = (you, agent, freshness, 1).
- AGSL shader: dot radius `(.25+.17·P^.6)·pitch·(1+blur)`, core `clamp(P²·1.1,0,.9)`,
  unlit grid alpha dark .06 / light .075 fading to 30% at edges, halo bloom .22P²,
  window fade 24dp smoothstep, glow lobes: strength .55, centre 28dp from ends, reach
  34+36·g in / 26 out, height .42, saturate ×1.5, rest glow .05, peak ×.3 dark/.19 light.
- **Pearl palette** (`DotScopePalette`, linear RGB): dark you (.86,.83,.77)=**#DBD4C4**, core
  (.98,.96,.92)=**#FAF5EB**, agent (.70,.75,.84)≈**#B3BFD6**, core (.92,.95,1)=**#EBF2FF**;
  light you (.62,.53,.40)=**#9E8766**, core (.47,.38,.26)=**#786142**, agent (.40,.47,.58)=**#667894**,
  core (.24,.31,.43)=**#3D4F6E**. Dictation forces agent:=you colours.
- Quiet: level ≤**0.02** for **1.5 s** → draws every other frame. Paused when covered/
  backgrounded (clock resets on resume). Reduce Motion: one still frame
  (`still()`: live=connected, t=4.125).

Simplified Canvas recreation: dots on the 3.5dp grid; per column compute two trace ys from the
history of smoothed level with a travelling delay (x/430 s), brightness from envelope;
draw dot radius ∝ brightness, colour lerp base→core by P², alpha from P; unlit dots at
.06 alpha. Skip bands/kick for a close approximation (see §C).

## B.6 Transcript reveal & state machine

`DictationFeature.Phase`: `Idle → Preparing → Recording → Finishing(send?) → Idle`
(`Ready` flips Preparing→Recording when the model is in). `Hold(text, isLocked, armed)` exists
only for press-started recordings (mic-hold and tap-lock); TalkBack `MicTapped` has no hold.

- Each `Updated(transcript)` **replaces the whole text** (`base + transcript`, base = typed
  text, space-normalised). No typewriter, no per-word animation anywhere.
- With a hold: text goes to `Hold.text` only — **invisible** while holding/locked; released
  to the draft on stop/finish (`dictationStopped`), discarded on cancel, sent on send.
- Without a hold (TalkBack tap): streams live into the draft as partials arrive.
- Recogniser stream: volatile partial = current tail; finals appended with a leading space
  (`finalized + result`), blank results dropped. `Stopped` carries words unless error ∧ no words.
- Release unarmed while Recording → `finish(Send/Steer)`: capture stops immediately, stream
  stays alive for the final transcript, then the draft is sent (deferred until stream closes).
  Release while Preparing → locks hands-free instead (permission prompt took the touch).
  Release while `Finishing(send)` + new press → old recording becomes `Sending` and goes out
  on its own; new press records into an empty draft.
- Stop (bar ■ / notification) → `finish(Insert)`: words land in draft, no send. Send (↑) →
  `finish(Steer|Queue)`. Cancel (slide-left release / × while locked) → `stop()` discards
  buffered audio and stream.
- Backgrounding: `Finishing(send)` downgrades to insert; background recording otherwise
  continues (foreground service). Call claiming audio → yield: keep heard words in draft, discard rest.

## B.7 Audio pipeline (exact)

- **Capture** (`LiveCapture`): rates tried **[16000, 48000, 44100]** (first with min-buffer>0),
  `VOICE_RECOGNITION`, mono PCM16; buffer bytes = `max(min·2, 1024·2·4)` = ≥8192 B;
  dedicated `MAX_PRIORITY` thread, **blocking reads of 1024 frames** (~64 ms @16k, 21 ms @48k).
  Mic starts at touch-down, **before** the model loads; audio buffers into `DictationInput`
  (bounded 120 s @48k) and is replayed to the recogniser on connect — first words never clipped.
- **Level** (`DictationLevels.update`, per 1024-frame buffer): RMS dB =
  `20·log10(√(Σ(s/32768)²/N) + 1e−6)`, level = clamp((dB+48)/36) → **−48…−12 dB maps 0…1**.
  Set to 0 on stop. No smoothing here (smoothing lives in follower + simulation).
- **No VAD / no chunking of our own**: Android `SpeechRecognizer` does endpointing.
  C-V `BufferConverter`: downmix + linear resample (phase-carrying) to **16 kHz mono PCM16**,
  fed via `ParcelFileDescriptor` pipe (`EXTRA_AUDIO_SOURCE`, `EXTRA_SEGMENTED_SESSION`),
  `EXTRA_PARTIAL_RESULTS=true`, `EXTRA_PREFER_OFFLINE=true`, on-device recogniser when
  available (else default). Segment results are finals; partials are the volatile tail.
- **Model**: warm load on session open (`prepare`, never installs — Android install shows a
  dialog); a press may install (poll 1 s, grace 15 s decline, wait cap **5 min** while
  Preparing). Finish deadline **10 s** from Stop (setup+recognition). Failed install with no
  words → `LocaleUnsupported` (“Dictation isn’t available for your language yet.”).
- **Audio session holds** (`DictationHoldPolicy`, kept ready after a recording):
  Cancel **10 s**; Insert 15 s (8 s if other audio playing, 10 s if recorded <1.5 s);
  Send 12 s (0 s with media, 6 s back-to-back media repeat, 10 s if <1.5 s); Failed 0 s.
  Repeat window 15 s, short-press 1.5 s. No audio focus, no `MODE_IN_COMMUNICATION`, no
  Bluetooth SCO (wired/USB mic preferred, else built-in). Hold ends early on: sent (insert
  holds only), left session (insert only), call, expired, background, other-audio-began,
  claimed by a call, media reset.
- **Interruptions** end capture (finalise what was heard, no hold): call audio mode,
  client silenced by another recorder, routed-device change, `ERROR_DEAD_OBJECT`.
- **Background**: `DictationRecordingService` mic foreground service (`START_NOT_STICKY`,
  skipped without RECORD_AUDIO), notification id **4102** channel `dictation`, deferred 10 s
  so short dictations show nothing; hands-free recordings raise the Live Update in its slot.

## B.8 Theme colours for the bar (default OpenCode brand palette)

Light: text **#161616**, canvas **#FFFFFF**, surfaceStrong **#EEEEEE**, secondaryText #5C5C5C,
accent **#242424** (= send bg), send fg = white (high-contrast choice vs #11131A).
Dark: text **#EDEDED**, canvas **#161616**, surfaceStrong **#3A3A3A**, secondaryText #AEAEAE,
accent **#DBDBDB** (= send bg), send fg = #11131A-ish dark (0.0667,0.0667,0.0784 ≈ #111114).
Held circle = `text` bg with `canvas` glyph ⇒ light: #161616 circle, white mic; dark: #EDEDED
circle, #161616 mic. Lock target = surfaceStrong (#EEEEEE/#3A3A3A), armed fill = text colour.

---

# C. Recreation specs (Compose Canvas / Slint)

## C.1 Bloub face — Compose Canvas (and Slint)

Coordinate system: work in units where body radius = 100; viewBox 316 wide ⇒ scale = boxPx/316,
translate centre. Per frame (30–80 fps):

1. **Body**: compute 64 radii for current shape (formulas A.2.1; morph = lerp radii arrays,
   easeOutQuint over .45 s), rotate/scale/offset (silhouette transform per pose, e.g.
   thinking circle r=16.5 units at (−1.3,0); sleep r=15.85 bobbing), build Catmull-Rom path
   (tension 1/6). Fill = body colour. (OpenBot rect+mask ≡ clip path + fill.)
2. **Eyes** (draw over body in *background/paper colour* to mimic the mask holes, or black
   for plush-style): for each eye, centre = surface point at angle `atan2` of projected
   ±split direction × surface radius(angle); shape = stadium w×h (A.2.3 table; default
   18.6×41.2 units) transformed by gaze basis (yaw/pitch/roll + wander noise A.2.6) and
   scaled vertically by `open' = .06+.94·open·lid` (lid from blink scheduler: gaps
   1.9–4.6 s after 1.4 s, 18% double, .18 s tri-wave 45/55). Expression morph = lerp
   (gaze, split, w/h/tilt/open) easeOutQuint .45 s.
3. **Extras by pose**: thinking dots (2 circles r≈16.5 units at x=∓55 units pulsing),
   sleep dot r=15.85, notify blue dot #2496e8 r=15 units at −42° dist 100.3 + bump scale,
   burst dots behind body (draw before body), rainbow arcs (stroke paths with 3-stop
   HSL(.55,.62) gradients — in Canvas: `Brush.horizontalGradient(3 stops)` rotated per arc).
4. **Life**: wander noise `C(t,T,p)` exactly as A.2.6 (dYaw ≤ ±7.1°, dPitch ≤ ±5.5°,
   dRoll ±2.2°, drift ±0.7 units, breath sy ±0.5% @3.4 s). Blink only when eyes visible.
   Per-agent phase offset: hash(seed) mod 1.4 s (FNV-1a32 / 2^32 × 1.4).
5. **States to expose**: idle/working(thinking→flat: idle+attentif+rings)/waiting(notify+curieux)/
   failed(triste)/responded(heureux)/connecting(swirl+attentif)/asleep(somnolent)/hover faces/wink/wide.
   Working-face cycling 700–3200 ms random expression; activity hold 1400 ms.
6. Reduced motion: freeze at pose t=0 (state∈{wink,wide,notify} keep own pose).

Slint: identical math in Rust; per frame build Path command strings for body + 2 eyes +
extras, set on `Path { commands }` elements inside a 316×316-unit container scaled to the
slot; arcs as stroked paths with `brush: @linear-gradient(...)` recomputed per frame.

## C.2 Dynamic Island / side dock — Compose (Canvas + Box) / Slint

Island (top-centre, black #000):
- Compact pill: width = notchW + 76 (ear 38/side) or measured status width (minima
  notch 360 / island 212, base 412/280 — §A.5), height 32 (×heightPercent/100, ≥ notchH);
  expanded width 420 (590 wide-mode, 552 external-wide), external compact radius 16.
- Draw silhouette on Canvas: body rect inset by shoulder (6 compact / 19 expanded) with
  bottom corners r=14·cornerScale² / 24; shoulder fillets = quadratic paths
  `M0 0 Q1 0 1 1 L1 0Z` in shoulder-sized boxes at top corners; external = plain rounded rect.
  Shadow when expanded/hovered: blur 10px rgba(0,0,0,.6) (Compose `shadow`/`drawContext` blur or Slint dropshadow equivalent).
- Springs → Compose `spring(dampingRatio, stiffness)`: open (.42, ζ1, k223.8), close (.45,
  ζ1, k194.9), content (.34, ζ.88, k341.5), hover (.4167, ζ.7, k227.4), morph-pill (.5, ζ.8,
  k157.9). Slint: implement analytic `springProgress` (spring-motion.ts formula) in Rust and
  drive width/height/opacity/blur keyframes sampled at 32 steps over `response` seconds.
- Hover: +32w/+8h grow, content scale L1.22/R1.08 ±10px/Y4 (450 ms bezier(.22,1,.36,1) =
  `CubicBezierEasing(0.22,1,0.36,1)`); expand after 300 ms hold, collapse 100 ms after leave.
- Content: enter delay 90 ms blur 4 (460 open/450 close), exit 280 ms; mode swap per §A.5
  (160 out / 420·450·240 in, scale .965→1, blur 4). Compact avatars 20px, expanded 32px.
- Idle greeting: skip or port (hover-only, 8 s cycle, 3 flip motions — values in §A.5).

Side dock (right edge): stage 462 wide in a 502×640 window; panel 380×560 r24 offset 18 from
a 64-wide seat column (44px seats, 54 pitch, ≤8 visible, avatar 40px); silhouette = cubic
profile (§A.6) + goo filter (blur σ9, alpha contrast 24/−11 — Slint: approximate with a
soft shadow/blurred union path, exact goo needs SVG filter, not available ⇒ draw neck path
explicitly, spec in A.6). Springs are physics k/c (OPEN 190/19, CLOSE 280/33, tuck 260/22,
stretch 300/30, max stretch 14, tuck 96px). In Compose use `spring()` approximations:
ζ = c/(2√k): open ζ=.69 (~k190), close ζ=.90 (k280), tuck ζ=.68, stretch ζ=.87 — or a tiny
Euler integrator copied from `liquid.tsx` (4 substeps, dt≤1/30).

## C.3 Dictation — Compose Canvas recreation (exact parameters)

State machine + gesture (port verbatim): tap <0.3 s & <10dp & unarmed → lock; slide up 56dp →
lock-armed; slide left 96dp → cancel-armed (hysteresis 9dp, dominance .15, weights smoothstep
30–60°); release armed commits, release unarmed (Recording) → send, interrupted → lock.
Guides appear at 90 ms. Haptics: tap/selection/threshold/cancel/error as §B.4.

Canvas (one `DrawScope` per frame, driven by `withFrameNanos`):

1. **Hold circle**: centre = mic centre + follow (formula §B.3, spring .18s ζ1 per axis);
   diameter animateFloatAsState(guides? 68 : 34·fontScale capped 44, microIn .26/bounce.15);
   fill `text` colour; scale ×(locked? .8 : sent? .5 : 1)×(1+swell·.1); alpha microIn/Out;
   sent-from-hold additionally y −36dp on swap-easeOut(.22). Mic glyph: Material `Mic` icon
   26dp (grown) / 18dp, tint = canvas colour. Lock target 38dp at centre.y−83dp (surfaceStrong
   circle; armed: text-colour fill scale 1.1, Lock/LockOpen glyph 15dp), chevron-up 12dp at
   centre.y−49dp, both alpha = guides·(1−progress·.6).
2. **Swell follower**: `v += (level−v)·min(1,dt·(target>v ? 18 : 6))`, dt≤.1.
3. **Dot scope**: grid pitch 3.5dp (min 3px), odd rows ≥5. Per frame: level from RMS
   (−48…−12 dB → 0…1, clamp). Smooth voice level τ=.035/.095. Two traces:
   `y1 = mid − half·tanh((helix + .7·half·spread)/half)·ends(x)` with delay = x/430 s into a
   512-sample (240 Hz) history of (amplitude, 4 band groups); carrier phase += 2π·dt·(.14+.22·energy);
   breath .5+.5sin(2πt/5.5) scales rest offset. Agent trace mirrored (own = width−x), driven by
   level·.85, phases offset. Dots: radius (.25+.17P^.6)·pitch inside window, colour
   lerp(pearlBase→pearlCore, core=clamp(P²·1.1,0,.9)·freshness), unlit alpha .06 (dark) with
   edge fade; window insets = bar insets (leading 84 holding / 56 locked; trailing
   `max(6, width−micX+48)` holding / 104 locked, +6 outset) easing k=dt·12, fade 24dp.
   Quiet (≤.02 for 1.5 s) → draw every 2nd frame.
4. **Bar buttons**: 34dp circles (cap 44 by fontScale), stop glyph 12dp `#161616/#EDEDED` on
   #EEEEEE/#3A3A3A, send glyph 18dp send-fg on accent (#242424 light / #DBDBDB dark);
   reveal scale .6→1 microIn; spinner 16dp/2dp while finishing/sending; press scale .97
   (easeOut .1 in / microIn .26 out); glyph swaps per `controlGlyphSwap` (§B.4).
   Bar presence: fade+scale .96→1 (microIn in / microOut out, 400 ms tap-guard after lock).
5. **Transcript**: no reveal animation — replace draft text wholesale per partial
   (`base + transcript`); in hold mode keep it off-screen until stop/send. (TalkBack/no-hold
   mode streams live into the field.)

Audio (if porting the pipeline too): AudioRecord VOICE_RECOGNITION mono16 @16k preferred
(48k/44.1k fallback), 1024-frame blocking reads on a max-priority thread; level per buffer as
above; resample linear to 16k mono; Android `SpeechRecognizer` segmented session with
`EXTRA_AUDIO_SOURCE` pipe + partials (finals spaced). Session holds/VAD-free endpointing per
§B.7. In Slint (no Android recogniser), feed the same 1024-frame/16k mono buffers to your
engine of choice and keep the level→scope mapping identical.

## C.4 Cross-checks

- Both repos' spring maths agree (`ω=2π/response`); OpenBot `springProgress` ≡ Compose
  spring with stiffness ω² — safe to interchange numbers above.
- OpenBot island springs were verified in two places (`dynamic-island.tsx` local
  OPEN .42/ζ1 etc. vs `spring-motion.ts` ISLAND_* used by MorphPill) — use the local ones for
  the island, ISLAND_* for the generic pill.
- Unverified-by-design items: `PlushBot` shading internals (package absent), the CSS consumer
  of `--agent-avatar-breathe` (var set, no rule found in `packages/ui`), Bloub calibration
  table `Dt` (computed at runtime by scan — values not stored in repo).
