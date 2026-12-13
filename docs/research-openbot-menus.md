# OpenBot — exact menu / settings organisation (recreation spec)

Source: `nightly-labs/openbot` cloned at `/tmp/opencode/refs/openbot`. This is a
page-by-page map of what the real app renders, in render order, with the exact
English (en) labels from `packages/i18n/src/messages/en/*.ts`, the exact
Lucide icon names, and the exact option/colour/shape orderings from the
source constants. Where behaviour is conditional (platform, server
capability, plan, sign-in) the condition is stated.

## 0. Icon set and global frame

- **Icons: Lucide, via `lucide-solid@1.84.0`**, re-exported from
  `@openbot/ui` (`packages/ui/src/icons.ts`). Every PascalCase name below
  (`Bot`, `Waypoints`, `PanelLeft`, …) is that Lucide name. Do not substitute
  a different icon font.
- Hand-drawn exceptions (keep as inline SVG, 20×20 viewBox unless noted):
  `SearchIcon`, `PlusIcon`, `EditIcon`, `DeleteIcon`
  (`packages/ui/src/features/sidebar/SidebarIcons.tsx`);
  `ServerSettingsGlyph` (two stacked server rects) in
  `ServerActionItems.tsx`; `RemoteDesktopIcon` and `StopIcon` in
  `ConversationIcons.tsx`; the "responded" check in the sidebar indicator;
  brand marks: `AppLogo`, `ProviderLogo`, `ServerPlushLogo`,
  `ServerMark`, `CreditIcon`, `DiscordMark`.
- **Agent faces (“Bloub”)**: `@norbert_bodziony/bloub@0.7.0`. A face = shape
  (silhouette) + expression + head colour, derived deterministically from a
  seed string (`packages/brand/src/bloub-avatar.ts`). Supported silhouettes
  = all Bloub `SHAPES` except `goutte`; seeded order is
  `cercle, galet, squircle, capsule, triangle, hexagone, nuage, goutte→replaced, carre, losange, pentagone`
  plus named look-alikes `fantome→squircle, meduse→galet, poulpe→nuage`.
  Expression ids seen in code: `attentif, curieux, neutre, surpris, triste,
  heureux, somnolent`. Face "moods" (`bloub-avatar-motion.ts`):
  idle (expression null), working (`attentif` + rings + breathe 0.03),
  waiting (`curieux`), failed (`triste`), responded (`heureux`),
  connecting (`swirl` state + `attentif` + rings), asleep (`somnolent`).
  Shape-safe animation states: `idle, wink, wide, notify, swirl`.
  Global motion toggles live in Settings → Appearance → Motion (below);
  per-agent face/colour editing lives in agent setup / Edit agent, **not**
  in app Appearance.

### App frame (left → right)

```
┌────────┬───────────────┬──────────────────┬─────────────────────────────┐
│ PageRail│ ServerRail*  │ Sidebar          │ Main pane                   │
│ (icon  │ (server strip│ Topbar           │ Conversation / agent setup  │
│  rail) │  only in     │ Search row       │ / channel / DM / tasks      │
│        │  "rail" view)│ Tabs (All/…)     │ WindowPageView overlays     │
│        │              │ Nav sections     │ this pane for rail pages    │
│        │              │ Footer cards     │ (dashboard, workflows, …)   │
└────────┴───────────────┴──────────────────┴─────────────────────────────┘
```
* `WorkspaceShell.tsx` renders `WorkspacePageRail`, then `WorkspaceFrame`
  whose `left` slot is `WorkspaceServerRail` + `WorkspaceSidebar`, then the
  middle pane (`WorkspaceConversation` / `WorkspaceAgentSetup` /
  `WorkspaceChannelConversation` / `WorkspaceDirectConversation` /
  `TasksPanel`), plus `WindowPageView` when a rail page is open, plus
  `WorkspaceOverlays` (SettingsModal, ServerSettingsModal, dialogs) and
  `AgentDockHost`.
* Compact sidebar width: `LEFT_PANEL_COMPACT = 88px` (`layout-constants.ts`).
  The left panel is resizable (`WorkspaceLeftPanelResizer`); `PanelLeft`
  toggles closed / compact.

---

## 1. Left icon rail — `PageRail` (`packages/ui/src/features/window/PageRail.tsx`, wired in `WorkspacePageRail.tsx`)

A vertical `<nav aria-label="Pages">`, hidden entirely in secondary/chat/
email/dashboard windows, in remote-desktop fullscreen, and when there are
no servers. Every button is a ghost `window-rail-button` with a
`MotionTooltip` (right side). Pinned-page buttons also have a right-click
context menu (below). Top-to-bottom:

### 1a. Top group

| # | Icon (Lucide) | Tooltip / aria-label | Opens |
|---|---|---|---|
| 0 | `AppLogo` (brand) | “OpenBot website” | Only rendered when a logo is passed — on non-macOS (`platform !== "darwin"`) with the build `variant`. Plain mark, or a link to the website. |
| 1 | `Bot` | “Agents” (`app.rail.agents`) | Agents page: shows the sidebar + conversation, clears any window page (`windowPage.showAgents()`), re-opens sidebar if closed. Always present, always first. `aria-current="page"` when current. |
| 2.. | *pinned pages, in pin order* | per page below | see below |
| last | `Ellipsis` | “More” (`app.rail.more`) | Dropdown (`right-start`) listing **all** available pages; each row = page icon+label (click opens) + a `Pin` checkbox item (“Pin {name} to the rail”). `aria-current` when the current page is inside the menu but not pinned. |

**Pinnable pages** (`PAGE_RAIL_PINNABLE_PAGES`, in this fixed order — this is
also the order inside the More menu). A page only exists if its callback is
provided (capability/plan/server dependent, see condition):

| Page id | Icon | Label | Condition to appear at all | Opens |
|---|---|---|---|---|
| `dashboard` | `LayoutDashboard` | Dashboard | server has dashboard | Dashboard page. Right-click menu extra: `AppWindow` “Open in own window” (`dashboard.page.openWindow`). Auto-pinned when it has cards > 0 (`railPinnedWithContent`). |
| `workflows` | `Waypoints` | Workflows | always (desktop) | Workflows page (preloaded on hover/focus via `WorkflowsPage.preload()`) |
| `tasks` | `ListChecks` | Threads | local server or `AGENT_TASKS_CAPABILITY` | Tasks panel as middle pane |
| `schedule` | `CalendarClock` | Schedule | always | Schedule page |
| `usage` | `ChartArea` | Usage | always (in pages list; pinnable) | Usage popover/page (`onUsage`, anchored to the button) |
| `library` | `GalleryVerticalEnd` | Library | server has storage | Library page |
| `providers` | `Sparkles` | Providers | active server has provider settings | **Server Settings modal, Providers section** (`openServerSettings(id, btn, "providers")`) |
| `crm` | `BriefcaseBusiness` | CRM | can administer + `CRM_CAPABILITY` + CRM enabled | CRM page. Menu extra: `Plug` “Connectors” (`crm.connectors.title`) → CRM page at connectors. |
| `email` | `Mail` | Email | server has email + enabled | Email page. Menu extra: `AppWindow` “Open in own window”. |

Pinned-button context menu (right-click): page-specific extras above, then
`PinOff` “Unpin” (`sidebar.unpin`). Unpinning returns the page to More.

### 1b. Bottom group (`window-rail-end`, in this order)

1. **Server resources** (`RailServerResources`) — CPU/memory meter for the
   active server. Only when machine-resources capability + admin + (local
   or online). **Hidden by default** (`PAGE_RAIL_HIDDEN_BY_DEFAULT =
   {"serverResources"}`); shows only when usage is high unless “Always
   show server use” is on.
2. **Usage rings** (`RailUsage`) — one ring per provider usage row that fits
   (measured dynamically, `START_RING_PLACES = 5`, min 1 free slot); overflow
   providers collapse into one “+N” ring button (`app.rail.moreUsageCount`).
   Ring tone = `usageTone(percent)`. Tooltip/card = provider windows,
   remaining %, reset times; click opens Usage; refresh icon re-fetches.
3. **Custom-agent usage** — one button per local custom agent: `ProviderLogo
   provider="acp"`, tooltip “{name} usage. Open usage”, card with name +
   usage text. Opens Usage.
4. **Media credits** — one button per media provider (`sunra`,
   `higgsfield`): `ProviderLogo`, compact available-count under the logo
   (tone: neutral if no quota & >0, critical if 0, else usage tone), and a
   small number badge when there are ≥2 rows. Click → opens the Skills
   marketplace at that provider plugin (`setPendingPluginSlug`).
5. **Credits** — hideable. If balance is unknown: `CreditIcon` tile button
   (“Credits”). If known: `CreditsRailChip` pill showing balance (+welcome
   bonus), with popover (agents-can-use toggle, ask-toggle, wallet name,
   Move, prices). Click opens Credits page. Badge meaning: the number is
   the credit balance of the active server's wallet.
6. **Marketplace** — `Store` icon, “Marketplace”. Hideable. Opens Skills
   marketplace overlay (also reachable from sidebar topbar `Puzzle`).
7. **Help** — `CircleQuestionMark` (`RailHelpMenu` → `HelpMenu`), hideable.
   Dropdown (`right-end`):
   - Label “What’s new”, then up to 3 latest release rows (headline +
   date) → reopen What's New.
   - `Gift` “Full changelog” → external changelog.
   - separator
   - `BookOpen` “Guides” → external.
   - `CreditIcon` “How credits work” (`billing.credits.explainer.title`)
     → Credits explainer dialog (+ prices link).
   - `DiscordMark` “Join the Discord” → external `discord`.
   - `Bug` “Report a problem” → external.
   - `Megaphone` “Send feedback” (`account.menu.sendFeedback`) → external.
8. **Settings** — `Settings` gear, “Settings”. Opens the **app Settings
   modal anchored to the button** (`openAppSettings`), or the full-window
   Settings page (`windowPage.openSettings`) — `SettingsPagePlacement`
   decides modal vs page. **Badge:** a plain dot (`window-rail-notice`)
   when an app update is ready/installing/available *and* the sidebar is
   compact; then the click goes straight to Settings → Updates and the
   tooltip becomes “Settings. {notice}”.
9. **Server slot** (`window-rail-server-slot`) — the computer/server
   switcher, §1d. Sits at the very bottom, separated from Settings.

### 1c. Rail right-click (hide/show)

Right-clicking the rail itself opens a context menu (“Pages”):
- `EyeOff` “Hide {name}” / `Eye` “Show {name}” for each hideable item
  (`PAGE_RAIL_HIDEABLE_ITEMS = credits, marketplace, help`) that is
  present. Hiding shows a toast “{name} is hidden — Right-click the rail
  to show it again.” with an Undo action.
- If server resources exist: `EyeOff` “Show server use only when high” /
  `Eye` “Always show server use”.

### 1d. Bottom computer/server switcher — `ServerMenu` (`rail` mode)

Rendered in the rail's server slot (desktop app only,
`platform.appInfo()`). Trigger = `window-rail-button window-rail-server`:
one `ServerMark` per active server (normally one), tooltip = server name
(or “… is asleep because nobody used it…” / “… is waking…” for hosted
sleep). A sleep dot overlays the mark when the hosted server sleeps/wakes;
a plan-days count badge (`ServerPlanCount`) overlays when a hosted plan
ends soon. Click opens the menu (`DropdownMenu`, `right-end`, gutter 10);
right-click / `Shift+F10` opens the server-actions context menu directly.

**Server identity / icons:** `ServerMark` = server `logoUrl` image if set,
else `ServerPlushLogo(seed = server.id, appearance)` — a Bloub plush whose
automatic colour is seeded from the server id
(`rouge, orange, ambre, vert, turquoise, bleu, violet, rose`). The local
server ("this computer") is just a server with `kind: "local"` /
`thisComputer: true`; sidebar fallback name is “Local”
(`sidebar.topbar.localServer`). There is no separate “This computer”
button — switching = clicking another server row.

**Menu contents depend on the layout view (`serverView`: `"rail"` |
`"menu"`, default `"menu"`; switchable from the menu itself, § below):**

- *rail view* (fallback branch): credits card (if available), wrapped
  card (if any), then `ServerActionItems` for the **active** server.
- *menu view*: plan-end banners (one per ending hosted server, with Renew)
  → credits card → wrapped card → group label “Servers” (`server.rail.label`)
  → one row per server (in `orderedServers()` order): check circle
  (`Check` when active) + `ServerMark` + name + sleep dot + `BellOff`
  (size-3, when notifications muted) + plan chip + `ChevronRight`.
  Clicking a row **switches** (`onSelect(server.id)` → sets active server,
  reloads that server's scope/data; clicking the active one just closes).
  Hover/`ChevronRight` opens a submenu: that server's credits card +
  its `ServerActionItems`. Then: “Hidden servers” folder submenu if any
  (`Folder` + count; rows: mark + name + `Eye` “Show {name}”) →
  `+` circle “Add remote server” / “Add a server” (`server.rail.addRemote`
  / `add`) → `+` circle “New server on this computer”
  (`server.local.createTitle`, only if creatable) → `Server` icon “New
  server on another computer” (`server.install.title`, if offered) →
  separator → active server's `ServerActionItems`.
- Always at the bottom: separator → **Server layout** submenu
  (`AppWindow` icon, label “Server layout”, trailing text = current view
  “Server rail” / “Server menu”) → radio items:
  `PanelLeft` “Server rail” (`server.menu.layoutRail`), `ChevronsUpDown`
  “Server menu” (`server.menu.layoutMenu`).

**Credits card** (both views): row “Your credits” + balance amount
(click → Credits page for that wallet), below: `CreditIcon` tile +
“Buy credits” label + “Get” button.

**`ServerActionItems` order** (used in menu submenu, rail context menu,
sidebar rail context menu — `ServerActionItems.tsx`):
1. Mute server — `BellOff` submenu “Mute server”: For 15 minutes / 1 hour /
   3 hours / 8 hours / 24 hours / Until I turn it back on; or if already
   muted, `Bell` “Unmute server” + detail “Muted until {time}”.
2. `Bell` “Notification settings” + trailing current level
   (All / Needs me / Nothing) → opens Settings → Notifications focused on
   that server.
3. separator
4. custom server glyph “Server settings” → Server Settings modal.
5. separator, then (when allowed): `EyeOff` “Hide server” (moves to Hidden
   servers folder); `RotateCcw` “Restart server” (remote + admin/hosted);
   `LogOut` “Leave server” (danger, remote non-owner); `Trash2` “Remove
   server” (danger, remote owner); `Trash2` “Delete server” (danger, local
   deletable).

**Keyboard switching:** `⌘/Ctrl+1…9` selects `orderedServers()[n-1]`
(`WorkspaceServerRail.tsx`; also the fixed “Switch server” shortcut
⌘1–⌘9). `Alt+↑/↓` reorders a focused remote server in rail view;
`Shift+F10` / `ContextMenu` key opens its actions.

### 1e. The alternative server strip — `ServerRail`

When `serverView === "rail"` (and desktop, main window), a second vertical
strip appears **between the PageRail and the sidebar**
(`WorkspaceServerRail`, `serverRailVisible()`): local servers first (not
draggable), then the remote servers as a draggable `<ul>` (drag to reorder;
hidden folder below; `+` add button last — plain tooltip button, or a
dropdown with Add remote / New on this computer / New on another computer
when those exist). Each server button: `ServerMark`, `BellOff` badge if
muted, plan-days badge if ending; active = pressed. Tooltip (right):
`{name} · on this computer · asleep/waking · muted until… · {plan}`.
Right-click = `ServerActionItems`. In `"menu"` view this strip is gone and
switching happens from the sidebar topbar name button and the rail-bottom
`ServerMenu` only (the rail-bottom menu still works in both views).

---

## 2. Sidebar (`Sidebar` → frame/topbar/search/tabs/nav/footer)

`WorkspaceSidebar.tsx` → `@openbot/ui` `Sidebar` (`Sidebar.tsx`):
`SidebarFrame > SidebarTopbar, SidebarSearch, SidebarTabs>SidebarNav,
footer, SidebarDialogs`. Frame = `<aside id="agent-sidebar"
aria-label="Agent navigation">`. In compact mode (88px) the search row,
tabs and footer are hidden and rows become avatar-only; tooltips carry
name/title/preview.

### 2a. Topbar (`SidebarTopbar`)

Drag region (`window-drag`), left→right:
- **Server name button** — or, when a server menu is supplied (desktop),
  the same `ServerMenu` in compact text form: `ServerMark`(s) + swapped
  server name + `Moon` (sleeping/waking) + `ChevronsUpDown` + plan count.
  Without a menu it's a plain button opening Server Settings
  (“Open settings for {name}”). Fallback name “Local”.
- Actions: `ArrowLeft` Back (disabled w/o history; tooltip “Back to
  {name}  {shortcut}”), `ArrowRight` Forward (same pattern),
  `CircleFadingArrowUp` server-update button (only when that server has an
  update; label “Update {name} to {version}” / progress title; shown
  top-right in expanded, and also in compact),
  `PanelLeft` collapse/expand sidebar (“Collapse sidebar” /
  “Expand sidebar”), `Puzzle` “Marketplace” (hidden when not compact-suppressed
  conditions: `marketplaceSupported !== false && serverMenu.view !== "menu"`).
- `DevWorktreeLabel` (build detail) trailing.

History back/forward target names come from `chatHistory`
(agent/channel/person names).

### 2b. Search row (`SidebarSearch`)

- **Search field button**: `SearchIcon` (custom SVG) + placeholder “Search”
  (`common.search`); aria “Search everything” (`conversation.globalSearch.title`,
  ⌘K). Opens the global search dialog — it is **not** an inline filter.
- **Filter button**: `Filter` icon; active-filter dot overlay. Dropdown
  (`SidebarFilterMenu`, bottom-end), in order:
  1. Radio “Show”: All chats / Agents / Channels (each with trailing count).
  2. Checkbox `Inbox`-less text rows: “Unread” (+count), “Working” (+count).
  3. Submenu `Folder` “Folders” (+ picked-count badge): “All folders”, then
     the folder tree as nested checkboxes with counts (indeterminate =
     `Minus` mark).
  4. Submenu `ArrowDownWideNarrow` “Sort chats”: Manual / Recent activity /
     Unread first in folders / Unread in a group.
  5. `X` “Clear filters” (only when a filter is active).
  Checks use `MenuMark` (`Check` in a `.ui-menu-check` box).
- **“+” new button**: `PlusIcon` (custom SVG), dropdown bottom-end:
  `Bot` “New agent”, `Hash` “New channel” (if channels), `FolderPlus`
  “New folder” (if layout mutable). “New agent” =
  `openAgentSetup()` (the page in §4).
- Compact mode: only a `SearchIcon` button remains.

### 2c. Tabs (`SidebarTabs`)

Horizontal `SlidingTabs` strip above the list (scrollable, wheel→horizontal,
edge fades, selected tab auto-revealed):
- “All” (`sidebar.tabs.all`) — always first.
- “Unread” (`sidebar.filter.unread`) — only if chosen in Edit tabs; shows a
  `Badge` with its unread count when > 0.
- One tab per chosen **folder** (name or “Unassigned”), each with unread
  `Badge` when > 0.
- Right end: `SlidersHorizontal` “Edit tabs” dropdown: checkbox “Unread”
  (`Inbox` icon) + checkbox per folder (`Folder` icon) with its unread
  count trailing.

Tabs filter the nav below (`sidebarTabs` scope); the filter menu's folder
selection is separate from tabs.

### 2d. Nav / chat list (`SidebarNav`)

Scroll area (`aria-label="Chat list"`), top-to-bottom:

1. **Filter-empty state** (when filtered and nothing matches): “No chats
   match these filters” + “Clear filters” button.
2. **Empty state** (no agents, none hidden, no people, not creating a
   section): `SidebarEmptyState` — “Create your first agent” button showing
   the draft agent's avatar (`sidebar.empty.firstAgent`).
3. **Pinned** (`SidebarPinnedGroup`, only if pins exist or a drag targets
   it): rows = avatar (agent `SidebarPinnedAvatar` or channel cluster) +
   name + title `Badge`; same status indicator as normal rows. Draggable
   to reorder (`Alt+←/→` too); empty drop target shows “Drag here to pin”.
   No heading text — pinned is conveyed by position + aria
   (“{name}, pinned agent/channel”).
4. **Needs you** (`SidebarWaitingGroup`, title `sidebar.waiting.title` =
   “Needs you” + count): chats waiting on the user (question / approval /
   browser takeover), rendered as waiting variants of agent/channel rows.
5. **Unread** (`SidebarUnreadGroup`, title “Unread” + count): unread chats
   not already above. Header right-click menu: `CheckCheck` “Mark all as
   read”, `EyeOff` “Turn off Unread group”, Sort chats submenu.
6. **Sections** (`SidebarSectionList`) — the configurable core. Order comes
   from the server sidebar layout:
   - Custom **folders** (nested, collapsible via `ChevronDown` in
     `SidebarSectionHeader`, sticky headers): name header + rows +
     child folders recursively. Create/rename via inline editor
     (`SidebarSectionEditor`: “New folder name” / “Rename folder”,
     validation: required + unique).
   - **Unassigned** (`sidebar.section.unassigned`) — agents/channels in no
     folder.
   - **People** (`SidebarPeopleSection`, title “People”; only when
     `peopleEnabled` = platform people + server `direct-messages`
     capability): one row per team member (below), itself a collapsible
     section, position set by `sidebarPeopleOrder`.
   Each section is headed only when custom sections exist or the list is
   filtered-out-empty.
7. **Hidden** (`SidebarHiddenGroup`, only if user-hidden agents exist):
   header “Hidden” + “{count} hidden” + `ChevronDown` toggle; rows are
   paused variants (mood `asleep`, detail “Paused since {date}”).
8. **Deleted channels** (only when “show archived” toggled): header
   “Deleted channels”, rows, or “No deleted channels.”

Right-clicking the free area of the list: `Bot` “New agent”, `Hash`
“New channel”, `FolderPlus` “New folder”, `CheckCheck` “Mark all as read”
(disabled when nothing unread), Sort chats submenu, “Hide deleted
channels” / “Deleted channels” toggle.

**Section header actions** (hover/right-click, `SidebarSectionHeader`):
collapse toggle, rename, duplicate folder (`sidebar.section.duplicate`),
new folder inside, move up/down, delete — see `SidebarSectionEditor` /
`duplicate-section.ts`. Folder pinning: agents can be *pinned inside a
folder* (`sidebar.pinnedInFolder`, `Pin`/`PinOff`-style mark in the row).

### 2e. Agent row (`SidebarAgentRow`)

Button row: [avatar + status badge] [name/title/time] [preview].
- Avatar: `AgentAvatar` (Bloub, `motion="idle"`, working-face variants by
  mood). Overlay badge `SidebarAgentIndicator` (bottom-right of avatar):
  - `working` → `TypingDots` (“Thinking”)
  - `routine` running/queued or `limited` → `Clock3`
  - `waiting` → `MessageCircleQuestionMark` (question) /
    `ShieldCheck` (approval) / `MousePointer2` (browser takeover)
  - `routine` failed → `X`
  - `responded` → check-mark SVG (“Responded”)
  - `unread` → count pill (rolls/bumps on change; sr-only “{count} unread”)
- Name line: `<strong name>` + `Lock` (when agent access is locked, title =
  lock reason) + `AppWindow` (when open in its own chat window) + folder-pin
  mark; role **title as a `Badge`** (`agent-role-badge`) when present.
  Right side: last-message **time**, **or** a wait chip (`Clock3`/wait icon
  + “Answer”/“Review”/“Take over”), **or** a limit chip (`Clock3` +
  reset time / “Limit”).
- Preview line: wait detail › thread-unread detail › hidden-since ›
  `agent.preview` (last message/snippet).
- Expandable **side threads** under the active agent (`SidebarAgentThreads`:
  “Show threads”/“Hide threads”, thread rows, “New thread” `MessageCirclePlus`).
- Drag (mouse): reorder within/across sections, drag onto Pinned group to
  pin, drag onto a folder to pin-in-folder. Right-click menu
  (`SidebarAgentContextMenu`) in order:
  `MessageCirclePlus` “New thread” · `AppWindow` “Open in new window” ·
  separator · `Pin`/`PinOff` “Pin”/“Unpin” · “Pin in folder” submenu ·
  `CheckCheck` “Mark read” (if unread) / `CircleDot` “Mark unread” ·
  `BellOff`/`Bell` “Mute agent”/“Unmute agent” · separator ·
  custom `EditIcon` “Edit agent” · `Copy` “Duplicate agent”
  (“Duplicating…”) · “Move to” submenu (sections; `SidebarMoveToSubmenu`) ·
  `Moon` “Hide agent” / `RotateCcw` “Restore” / “Restore to {section}” ·
  separator · custom `DeleteIcon` “Delete agent” (danger; confirm dialog:
  queue/memories/routines/workspace deleted, CLI-provider history kept).

Channel row mirrors this (`Hash`/cluster avatar, “#” name, context menu:
edit/delete/restore channel, pin, mute, move-to).

**People row** (`SidebarPeopleSection`): `TeamPersonAvatar` + name + time;
preview = last DM text or presence (“Online now” / “Offline”); unread
badge on avatar. Click opens the DM conversation. Draggable to reorder
people; `Alt+↑/↓` moves by keyboard. Only inside the People section.

### 2f. Sidebar footer

Hidden in compact mode. In order:
1. `SidebarAlertCards` — storage-full / machine-CPU-memory-disk alerts
   (`SidebarStorageCard`, `SidebarMachineCard`: title, “{used} of {total}
   used on {server}” / “· {percent} busy”, meter, “Free up space” / “View
   details”, dismiss `X`).
2. `SidebarPromoDeck` (only when no alerts shown) — at most these cards,
   in this order, each dismissible (`sidebar.chromeExtension.dismiss`,
   `sidebar.mobileApp.dismiss`):
   - Wrapped promo (`WrappedPromoCard`, `{year} Wrapped`) if available.
   - “Your agents, in Chrome” (`SidebarChromeExtensionCard`, crew avatars +
     “Add to Chrome”) if signed in.
   - “Your agents, in your pocket” (`SidebarMobileAppCard`, iPhone/Android
     install) if a local/mobile-connect server exists.
3. `SidebarCommunityCard` (only when no alerts and no promo cards and not
   dismissed): “Pull up a chair.” + body + “Join the Discord”
   (`onJoinDiscord`) / “Follow OpenBot on X” + dismiss.
4. `SidebarUpdateIsland` — app-update pill (e.g. “Update available”).

---

## 3. App Settings (`SettingsModal`) — every tab in order

Shell: `SettingsDialogShell` = left vertical nav (`Tabs.List`, aria
“Settings sections”, `orientation="vertical"`, automatic activation) +
right content with **per-tab heading (title + description)**. Rendered as a
dialog or as a full settings page (`SettingsPage`) depending on placement;
deep-linkable via `initialTab`/`openTab`. Default tab = `general`
(`hosted-servers` redirects to `billing`). A preferences-load failure shows
a danger `Alert` (`TriangleAlert` + Retry) atop General/Appearance/
App behaviour/Notifications/Dynamic Island/Updates.

**Nav order is fixed by `navItems` in `settings-tabs.ts`** (this is the
visual order; the `Tabs.Content` declaration order in the modal differs):

| # | Tab value | Nav label | Icon | Group heading above it |
|---|---|---|---|---|
| 1 | `general` | General | `Settings` | — |
| 2 | `appearance` | Appearance | `Palette` | — |
| 3 | `notifications` | Notifications | `Bell` | — |
| 4 | `voice` | Voice | `Mic` | — |
| 5 | `keyboard` | Keyboard | `Keyboard` | — |
| 6 | `profile` | Profile | `UserRound` | **Account** (`settings.sections.group.account`) |
| 7 | `billing` | Billing | `CreditCard` | Account |
| 8 | `referral` | Invite friends | `Gift` | Account |
| 9 | `mobile-connect` | Mobile Connect | `Smartphone` | Account |
| 10 | `app-behavior` | App behavior | `Power` | **This computer** (`settings.sections.group.thisComputer`) |
| 11 | `dynamic-island` | Dynamic Island | `PanelTop` | This computer — **only** when platform known & not a chat window |
| 12 | `agent-dock` | Agent dock | `PanelRight` | This computer — only when an AgentDock model is supplied & not chat window |
| 13 | `computer-use` | Computer Use | `MousePointer2` | This computer |
| 14 | `updates` | Updates | `CircleArrowDown` | This computer |

(`hosted-servers` with `Server` icon exists in the type but is never shown
in nav; it maps to Billing.) Tab descriptions (heading subtext):
General “Choose how chats work and what OpenBot shares.” · Appearance
“Choose the theme, colors, language and fonts.” · Notifications “Choose
how OpenBot alerts you.” · Voice “Dictation in the message box. Local
models run on this computer; ElevenLabs and Groq run in the cloud.” ·
Keyboard “Change the keyboard shortcuts on this device.” · Profile
“Manage how you appear in OpenBot.” · Billing “License, server plans,
payment method and invoices.” · Referral “Your invite link, your credit
and the friends who joined.” · Mobile Connect “Sign in securely on your
phone.” · App behavior “Choose how OpenBot starts and runs on this
computer.” · Dynamic Island “Choose when the island shows and how large
it is.” · Agent dock “Choose where the dock shows and which agents are
on it.” · Computer Use “Let agents on this computer's OpenBot see and use
its apps…” · Updates “Keep OpenBot current on this computer.”

Every tab is built from `SettingsSection` (titled card) + `ItemGroup`
(`settings-modal-card`) rows: `Item` (title + description left,
control right), `SwitchField` (switch), `Select` (`settings-modal-select`,
sm), `Button` sm outline/ghost. Rows below are in exact render order.

### 3.1 General (`SettingsGeneralTab part="general"`)

Section **Conversations** (`settings.conversations.title`):
1. “Send shortcut” (`settings.sendShortcut.title`) — *description: “Choose
   the keys that send a message on this device and browser.”* —
   `SendShortcutSelect`: **Enter to send** / **⌘Enter to send** (mac) /
   **Ctrl+Enter to send** (win/linux). Default `enter`.
2. “Sort chats” (`sidebar.order.title`) — `SidebarChatOrderSelect`:
   Manual / Recent activity / Unread first in folders / Unread in a group
   (same values as sidebar sort). Description: “Manual and Recent
   activity turn off the Unread group.”
3. Switch “Show agent steps” — open thinking/tool steps by default.
4. Switch “Compact message actions” — React/Reply/More + time beside the
   message vs under each message. Default on.
5. “Open external links in” — `ExternalLinkSelect`: Default browser /
   OpenBot / Other app… (reveals “Browser command” text field + Use).

Section **Permissions**: Switch “Link analytics to my account”
(long description: on = usage/reliability metadata with account id+email
to self-hosted analytics; off = random install id; chats/prompts never
sent). Default off.

Note: if no local server exists, a `DefaultServerRecovery` card is pinned
above General.

### 3.2 Appearance (`part="appearance"`) — theme, logo/chat colours, bubbles, fonts, motion

Section **Colors** (`settings.appearance.colorsTitle`):
1. “Theme” — `AppearanceSelect` dropdown: **System / Light / Dark**, then
   any saved theme palettes appended (palette names). Description: “Light
   or dark colors. System follows the setting of your device.”
2. Switch “Transparent window” (**macOS only**) — blurred desktop behind
   the window.
3. “Logo color” — swatch grid (`LogoColorPicker`), order is the contract
   order — first row around the wheel, second row neutrals:
   **rose `#d99293`, terracotta `#cb9071`, gold `#dcba70`, green `#7cc68a`,
   blue `#84adde`, lavender `#d6adf2` (default), pink `#dba3bd`,
   beige `#edcec3`, gray `#b4b4b4`, white `#fefdff`**. Selected = ring.
   (Non-production builds add the note “This build keeps its own logo
   color…”.) This recolours Dock/taskbar icon + Dynamic Island + in-app logos.
4. “Chat color” — `OwnChatColorTrigger` (your own message-bubble tint;
   “People on your servers see it too”). Picker = preset swatches
   (`CHAT_COLOR_PRESETS`, brand order):
   red `#f75d59`, orange `#eb7007`, yellow `#e5a50a`, green `#07b655`,
   cyan `#0eafa2`, sky `#06a8d3`, blue `#4699fe`, indigo `#8688ff`,
   violet `#b474f4`, magenta `#dc63c6`, pink `#f05b93`,
   plus custom colour editor (Hue slider + “Saturation and brightness”
   pad, Lightness, Hex field, format toggle, eye-dropper “Pick a color
   from the screen”, **None**). Named-colour resolution also knows the
   Bloub hues/presets below.
5. “Your bubbles” — `ChatBubbleStyleSelect`: **Solid / Tint / Classic**
   (`CHAT_BUBBLE_STYLES = ["solid","tint","classic"]`). “In a chat with an
   agent, your bubbles take the agent's color. Only you see it.”
6. “Chat background” — per-scheme picker (light/dark remembered
   separately; trigger shows the current scheme's value). Presets are the
   11 tints of `CHAT_BACKGROUND_PRESETS` (light: `#ffefed…#ffeff3`;
   dark: `#311b19…#2f1a21`, same red→pink order) + Default; unreadable
   colours are auto-readable-adjusted.
7. “Backdrop” — `ChatBackdropSelect`: **None / Neon coast / Fireflies /
   Jellyfish / Koi pond / Retro sunset / Snowfall / Upload…** (image ≤20MB
   PNG/JPEG/GIF/WebP/AVIF or video ≤100MB MP4/WebM). Scene behind the
   whole window on this device.

Section **Language and text** (`settings.appearance.textTitle`):
1. “Language” — `LanguageSelect`: System default + all locales.
2. “Interface size” — percent select from `APP_INTERFACE_SIZES`:
   **67, 75, 80, 90, 100, 110, 125, 150, 175, 200 (%)**. Default 100.
3. “Interface font” — `FontSelect kind="interface"`: Default (Inter) /
   System font (mac) / installed fonts.
4. “Code font” — `FontSelect kind="code"`: Default / installed fonts.

Section **Motion** (`MotionSwitches`, three switches):
1. “Background blur” — blur behind menus/dialogs (starts off w/o GPU).
2. “Moving agent faces” — faces blink/move (starts still w/o GPU).
3. “Startup animation” — agent animation while OpenBot opens.

> **Agent avatar shapes/colours/expressions are NOT here.** They are
> per-agent: setup page (§4) and Edit-agent/avatar editor. Bloub colour
> choices (`AVATAR_COLOR_CHOICES`, used there and for server marks):
> hue **0 red, 30 orange, 55 yellow/ambre, 100 lime `#8ece34`, 150 green,
> 185 cyan**, preset **sky `#38bdf8`**, hue **215 blue**, preset
> **navy `#34479c`**, hue **245 indigo `#5d67ee`**, **280 violet**,
> **320 magenta**, presets **pink `#f27ba5`, wine `#a8324e`,
> brown `#8b5e3c`, sand `#d6b98c`, grey `#a3a3a3`** (17 choices; labels in
> `agent.color.*`: Red, Orange, Yellow, Lime, Green, Cyan, Sky blue, Blue,
> Navy, Indigo, Violet, Magenta, Pink, Wine, Brown, Sand, Gray).

### 3.3 App behavior (`part="app-behavior"`, group “This computer”)

Section **Start and quit**:
1. Switch “Launch OpenBot at login” (only when platform reports it).
2. Switch “Restore the last workspace on launch” (default on).
3. Switch “Fast connection to servers” (`keepRemoteSessions`, default on).
4. “Hold ⌘Q to quit” select (**macOS**): **While agents work** (default) /
   Always / Never.
5. Switch “Use the graphics card” (**Windows only**); when changed since
   start, a sub-row “Restart needed” + “Restart OpenBot” button appears.

Section **Background**:
1. Switch “Show OpenBot in the menu bar” (mac) **or** “Keep OpenBot
   running in the background” (other platforms) — same underlying
   `keepRunningInBackground`.
2. Switch “Keep this computer awake” (routines on time on power).
3. Switch “Also on battery” (disabled unless awake is on).

### 3.4 Notifications (`SettingsNotificationsTab`)

Top-to-bottom (two generations coexist — new rules servers first, legacy
matrix servers second):

1. **“What you hear about” — NotificationRules** (only if any server
   supports rules): section title with scope “All my devices”.
   - *Defaults* card (`defaultsDescription`): every notification **kind**
     as a switch, grouped **When an agent needs me** — Questions
     (`kindInput`), Approvals, Sign-in requests, Browser handoffs — and
     **Updates** — Task replies, Thread replies, Channel messages,
     Routine results, Failures (each with the detail text from §i18n).
   - *Exceptions* card (`exceptionsDescription`): “Add an exception”
     (menu: Whole server / per agent / per channel) opens an editor
     dialog per target (“Edit notifications for {name}”):
     - “Notifications” — level radio: Use default / All / Needs me /
       Nothing / Custom (per-kind switches when Custom);
     - “Send to” — device checkboxes: Computer (desktop app + browser) /
       Phone (phone app + watch), plus “{device} only” summaries;
     - “Mute {name}” — Off / For 15m…24h / Until tomorrow (mute stops
       non-urgent kinds on all devices; Q&A/approvals still arrive);
     - “Remove exception” / Done.
   - *Between devices* card: Switch “Send to my phone only when I am
     away” (+detail); “Away after” picker (seconds/minutes segmented —
     time with no keyboard/mouse input).
   - Inherited rows read e.g. “Default: uses {server}: {summary}” /
   “Uses {server}: {summary}”; offline servers lock with “Offline. You
   can change it when the server is back.” + Retry when load fails.
2. **Legacy matrix** (only if older servers): title “What you hear about”
   scope “All my devices”, description “These servers need an OpenBot
   update for the choices above.” Per server: card with server name +
   level `SlidingTabs` (**All / Needs me / Nothing**), expandable to its
   agents, each agent with the same 3-level segmented control
   (`NotificationMatrix`). Mute/unmute via the rows' mute menu.
3. Section **This computer**:
   1. Switch “Desktop notifications” (default on).
   2. Switch “Show message preview” (disabled unless desktop on).
   3. “Test notification” row: ghost “Open system settings” (mac/win only)
      + outline “Send test”.
   4. “Play a sound when a task finishes” — `SoundChoiceSelect` over
      `TASK_SOUND_CHOICES`: **Off / Classic / Warm (default theme) /
      Mechanical / Bubbly / Clicky** (values `off, classic, default,
      mech, bubble, press`); selecting plays a preview.
   5. “Action sounds” — `ACTION_SOUND_CHOICES`: **Off / Warm / Mechanical
      / Bubbly / Clicky** (Off → `soundFeedback=false`, else theme set).

### 3.5 Voice (`SettingsVoiceTab`, store `settings-voice-store`)

Top: two **model cards** side by side (no section heading):
- **Speech recognition** (listen/dictation): active model name/logo,
  badges (**Recommended / Fastest / Most accurate / New**), description,
  per-preferred-language grades (A best … C, dash = unsupported), download
  size, **Change** button (opens model sheet), Download/Cancel while
  downloading (`Downloading…`, progress), note “Your voice server takes
  dictation now.” if a voice server routes dictation (with Use button),
  and “Paste a key to use {provider}” key note for cloud models.
- **Reply voice** (speak/TTS): same anatomy; note “Your voice server reads
  replies aloud now.” when routed.

**Model sheet** (`VoiceModelSheet`, opened by Change): title by kind,
search field (“Search models”), filter segmented **Show: All / Cloud /
This computer**, groups **Suggested for {languages}** / **On this computer**
(local + downloaded) / **Other models**; each row: name, badges, speed
label (Fastest/Fast/Medium/Slow), description, language grades, actions
**Use {name} / Download {name} / downloading progress / Remove {name} /
In use**; “Change languages” shortcut; empty text “No model matches the
search.” / “No model here knows all your languages well.”

Model catalogue (from `VOICE_MODELS` / `SPEECH_MODELS` + i18n descriptions):
- *Listen (local)*: Parakeet TDT 0.6B v3 (fast, auto-detects 25 European
  languages), Parakeet Ultra (fewer errors, same 25), Parakeet Unified
  EN 0.6B (English only, punctuated), Whisper/Whisper large-v3 turbo
  (slower, ~100 languages, settable language; the “large” choice when a
  language is picked for Parakeet), Qwen3 ASR 0.6B (30 languages incl.
  Chinese+English mix, auto), SenseVoice Small (Chinese/Cantonese/
  Japanese/Korean/English, auto), Zipformer Thai (Thai only, small),
  Cohere (14 languages, settable, ~4GB RAM), Bark 3.0 plus (English only,
  mostly lowercase).
- *Listen (cloud)*: Groq Whisper Turbo (fast), Groq Whisper Large
  (more accurate, slower), ElevenLabs Scribe (streaming, live text).
- *Speak (local)*: built-in model (“Reads replies aloud on this computer,
  in 31 languages”).
- *Speak (cloud)*: ElevenLabs Flash (fast), ElevenLabs Multilingual
  (natural, slower), ElevenLabs v3 (expressive, slow), ElevenLabs v4
  (best, 90+ languages, slow), ElevenLabs v4 Turbo (fast, 90+), xAI voice.

Section **Dictation** (`settings.voice.dictation.section`):
1. “Preferred languages” — value = comma list, ghost **Edit** button →
   `VoiceLanguagesDialog`: “Search languages”, checklist (all Whisper
   languages), limit message (“You can choose up to {limit} languages.”),
   models that know them best show first in sheets.
2. “Language” — flag-emoji + name select. Values: **🌐 Automatic** first
   (for Whisper/Parakeet-family), then languages sorted by display name.
   Locked + explanatory description for fixed-language models
   (`findsItself` / `englishOnly` / `thaiOnly` /
   `parakeetUnifiedEnglishOnly` texts); Parakeet special case copies the
   “wrong language → pick here, switches to Whisper large-v3 turbo
   ({size})” description.
3. API-key row (cloud listen model only): `{provider} API key` — password
   input “Paste the key”, **Save key** / **Remove key** (provider names:
   Groq, ElevenLabs, xAI, Gemini… via `VOICE_KEY_PROVIDER_NAMES`).

Section **Spoken replies**:
1. Switch “Read replies aloud” — dictated replies spoken; dictate again
   to stop.
2. “Voice” row (hidden when a voice server speaks): sample button
   `Play` “Listen” / `Square` “Stop” (plays “Hello. This is how your
   replies will sound.”) + voice select — local: **Female voice N /
   Male voice N**; ElevenLabs/xAI: their voice ids capitalised.
3. “Speed” — `ChoiceSegments` over `SPEECH_SPEEDS` (e.g. 0.8×…1.5× labels).
4. API-key row (cloud speak model only).

Section **Voice conversation**:
1. “Pause before sending” — segmented presets (`VOICE_TURN_PAUSES`,
   labels “{seconds} s”) + **Custom** popover (`Pencil` icon when custom):
   seconds input, range hint “Enter {min} to {max} seconds.”, Cancel/Save.
   Description notes Codex live finds turn-end itself.
2. “Push to talk key” — `TalkKeyRecorder`: caps display of the chord,
   click → “Press the keys” recording state, **Reset** button. Default is
   a modifier combo (see `voice-talk-key`).

Section **Live voice**:
1. “Codex live voice” switch — or, when signed out, the same row with
   description “Sign in to Codex with your ChatGPT account to use live
   voice.” + outline **Connect** button.
2. “Voice” select (Codex Live): **Automatic** + `CODEX_LIVE_VOICES` names.
3. “Account” row (`LiveVoiceAccountRow`): Automatic / specific ChatGPT
   account (“Choose an account whose plan includes voice.”) — disabled
   unless Codex live is on.
4. Switch “Gemini live voice” (Gemini 4 Live, own API key; voice + requests
   go to Google); when on, a Gemini API-key row appears.

Section **Voice server**:
- Row “OpenAI-compatible server”: **Not set up** + outline **Set up**, or
  saved host with summaries “Dictation · {model}” /
  “Spoken replies · {model} · {voice}” / “Not in use”, ghost **Edit** +
  **Remove**. Dialog (`VoiceServerDialog`): subtitle
  “OpenAI-compatible /v1/audio”, fields Address, API key (optional)
  (shows “Saved”), “Use for” toggles Dictation / Spoken replies with model
  + voice fields, Connect/probe (“Connecting…”, “Could not connect…”).

Download toasts (`ModelDownloadToasts`) confirm/cancel local model
downloads app-wide while this tab exists.

### 3.6 Keyboard (`SettingsKeyboardTab` → `KeyboardShortcutsSettings`)

Section **Shortcuts** (header action: ghost **Reset all**, only when any
override differs):
Editable rows in `SHORTCUT_COMMANDS` order — each row: command title +
key-caps button (`TalkKeyCaps`; click → record: “Press the keys” +
live caps; Esc cancels; invalid/reserved/taken refusals shown as the row
description: “Add a modifier key” / “The system uses this shortcut” /
“Used by {command}”) + ghost **Reset** (only when non-default).
Defaults (mac shown; non-mac = Ctrl instead of ⌘, Alt+←/→ for back/forward):

| Command | Default (mac) |
|---|---|
| New thread | ⇧⌘O |
| Previous thread | ⇧⌥↑ |
| Next thread | ⇧⌥↓ |
| New agent | ⇧⌘E |
| Search everything | ⌘K |
| Search in chat | ⌘F |
| Focus the message box | ⇧Esc |
| Go back | ⌘[ |
| Go forward | ⌘] |
| Show or hide the sidebar | ⌘B |
| Show keyboard shortcuts | ⌘/ |

Section **Fixed shortcuts** (read-only caps, not editable):
Open settings ⌘, · Stop all agents ⌘. · Switch server ⌘1–⌘9 (shown as a
range with “–”) · Zoom ⌘+ / ⌘− / ⌘0. (Browser build: only Open settings.)

### 3.7 Dynamic Island (`SettingsDynamicIslandTab`) — desktop, non-chat-window only

Section **Behavior** (`settings.notch.title`):
1. Switch “Show status in the MacBook notch” (mac) / “Show status at the
   top of the screen” (other) — `macBookNotch`.
2. Linux/Wayland only, when on: `XWaylandRestartRow` — “Restart needed” +
   description/unsupported text + Restart button.
3. Switch “Show idle island” (logo+greeting when idle; disabled if off).
4. Switch “Show on additional displays” (disabled if off).
5. Switch “Haptic feedback” (**mac only**, Force Touch trackpad).

Section **Servers** (title + “Choose the servers that show items in the
island.”): one row per server — `ServerMark` + name + status text
(online/muted/sleeping…) + switch (disabled when island off or server
muted); final switch “Show servers that you add later”.

Section **Size**: header action ghost **Reset to default** (disabled at
defaults/off). Live preview(s): mac shows two figures captioned “Built-in
display” (notch-sized island) and “External display” (free island);
non-mac shows the external one only. Below: **Width** slider (%,
`DYNAMIC_ISLAND_SIZE_LIMITS.widthPercent`) and **Height** slider (%) —
both disabled when island off; island never smaller than the notch on
notched displays.

### 3.8 Agent Dock (`SettingsAgentDockTab`) — only with a dock model

Section **Behavior** (`settings.agentDock.title`):
1. Switch “Show the agent dock”.
2. “Position” select: **Above other apps** (`screen`) / **In the OpenBot
   window** (`window`) (disabled unless shown).
3. Wayland XWayland restart row (when screen placement on Linux);
   no-compositor notice row (“Shown in the OpenBot window…”) when the
   desktop can't do transparent windows.
4. “Display” select (screen placement only): **With the OpenBot window /
   Main display / All displays / Display {n}…** (+ “Display not connected”
   for a stale saved choice).
5. “Screen edge” select: **Right / Left** (screen only).
6. “Dock size” slider % (`AGENT_DOCK_SIZE_LIMITS`, screen only; in-window
   dock follows interface size).
7. Switch “Hide when not in use” (auto-hide, screen only).
8. Switch “Show a strip at the edge” (screen + auto-hide only).
9. Switch “Show finished work” (results beside dock; needs shown).
10. Switch “Show agents with new messages” (active seats; needs shown).

Section **Agents on the dock** (per active server; description “The agents
of {server}. Each server has its own dock.”): per agent — `AgentAvatar`
(idle) + name + role title + switch (on-dock seats are a per-server ordered
list; empty state “This server has no agents yet.”).

### 3.9 Computer Use (`ComputerUseSetup variant="settings"`)

One section **System permissions** (“Permissions are managed by macOS.”)
with rows from the OS permission list (macOS):
1. `Monitor` icon “Screen Recording” — “Lets OpenBot see app windows.” —
   **Granted** badge (`CircleCheck`, success-light) when granted +
   outline button **Grant**/**Manage** (“Grant {permission}” aria;
   busy = “Opening…”). Opens the macOS pane (`Screen & System Audio
   Recording`); help popover (`ComputerUsePermissionHelp`: “Turn on
   {permission}”, drag-into-list steps, “Show in Finder”, “Drag to add”).
2. `MousePointer2` icon “Accessibility” — “Lets OpenBot click and type.” —
   same Granted badge + Grant/Manage (pane “Accessibility”).
Below: outline **Check again** (`RefreshCw`). State cards replace/frame
the section:
- loading: two skeleton rows (“Checking Computer Use”);
- unavailable/driver-missing/error: warning `Alert` (`TriangleAlert`,
  “Computer Use isn’t available yet”) + **Try again**;
- restart-required: warning alert “Restart needed” + **Restart OpenBot**;
- ready with no permission rows (non-mac): success alert (`CircleCheck`)
  “Computer Use is ready”, or limited warning “Computer Use is limited
  on this desktop” (`status.computerUse.inputRefused`);
- open-settings failure: danger alert (`Info`) “Couldn't open System
  Settings”.
Re-checks automatically on window focus. (On platforms needing no
permissions there are no Grant rows at all.)

### 3.10 Profile (Account group) (`SettingsProfileTab`)

- **Hero**: large `UserAvatar`, account name (`<h3>`), actions right:
  outline **Share** (`Upload` icon; only when activity stats exist) and
  outline **Edit profile** (`Pencil`). Edit dialog: Display name field
  (“Visible in shared workspaces.”, min/max/unsafe validation), profile
  photo: Add/Edit profile photo, Upload profile photo, Remove profile
  photo. Share dialog: generated activity image (copy/save, filename
  `openbot-activity.png`, caption “My last six months with OpenBot”).
- **Activity** (`ProfileActivity`, when supported): tiles — Tokens,
  Messages, Current streak, Longest streak, Peak day, “Past year” heat
  range, Since {date}; Insights row: Estimated cost / Top model / Most
  used provider / Busiest day; Most active teammates; Less↔More density;
  loading/empty/retry states. Header “Activity on this computer” or
  “Activity on {server}”.
- Section **Account**:
  1. “Email” row: description “Used to **sign in** to OpenBot.”, readonly
     email value + outline **Sign out** button (“Signing out…” busy,
     failure inline).
  2. **Delete account** row (`AccountDeletionRow`): title/description
     (“deletes your account {days} days after you confirm…”), dialog:
     “What happens” timeline (Today → deleted date; Deleted vs Kept lists:
     profile/name/picture, server connections/memberships/invites,
     sign-ins — kept: invoices, local agents/chats/files), hold-to-delete
     button (press 2s), scheduled state with **Cancel deletion**, blocked
     state + **Open Billing**.
  3. “Extension sign-in requests” row (when snoozed): “Hidden until
     {time}.” + **Turn back on**.
- Section **Account sessions** (when session APIs exist): header action
  outline **Refresh sessions** (“Loading sessions…”); per session:
  name + “· This device”, details “{Desktop|Mobile|Hosted server} ·
  Signed in {date} · Last active {date}”, hosted note, actions:
  **This device** badge (current) or outline **Disconnect** (“Disconnecting…”)
  → confirm dialog “Disconnect this session?”.

### 3.11 Billing (Account group)

`BillingPanel` (store-driven; sections in order): plan/license status
with **Manage payment** (billing portal) and **Contact us**
(`LicenseSection`), hosted-server plans + **Add server** when hosted
servers are available, payment method, invoices; then **Credits**
(`CreditsSection`: balance, per-server wallets, Buy) and **Credit
activity** (`CreditActivitySection`) when buying is wired. Exact labels
live in `billing.ts`; treat as a store-rendered panel, not static rows.

### 3.12 Invite friends / Referral (Account group)

`ReferralPanel`: invite link (copy), your credit, friends who joined list
(empty/error states from `referral-store`).

### 3.13 Mobile Connect (Account group) (`SettingsMobileConnectTab`)

Top heading + pairing context (“{server} pairs with phones” /
unavailable). Cards in order:
1. **Your phones** (“Phones that use OpenBot with this account.”): device
   rows (name, “Last active: {time}”, via “One-time code”/“Permanent
   link”) + **Disconnect {name}** (confirm info dialog). Empty state:
   “No phones yet” + “Chat with your agents… from your phone.” Header
   action **Add phone**.
2. **Add a phone** (“Is OpenBot installed on the phone?”): two choice
   cards — **Yes, sign in** (`signIn`: “Show a one-time code”) / **No, get
   the app** (`install`: “iPhone or Android”, App Store / Google Play QR
   codes, “Point the phone camera at the code, install OpenBot, then
   continue.”). Sign-in flow: steps “1 Open OpenBot on your phone. 2 Tap
   Scan QR code. 3 Point the camera at this screen.” + QR (label “Mobile
   Connect sign-in QR code”, caption “Scan in the OpenBot app”), states
   “{name} connected”, **New code**, “Code expired”, **Cancel code**,
   “No active code”.
3. **Permanent link** (“For a phone that you sign in often”): intro card
   “One code that keeps working” + privacy warning “Keep this code
   private” (hides in {time}; **Show code**/**Hide code**), QR, **Generate
   link** / **Generate new link** (replace confirm) / **Revoke** (confirm:
   “phones that signed in with a permanent link are disconnected”),
   “Created {date}” / “No phone uses it yet”.
4. **How devices connect** (`RemoteNetworkRouteChoice`): segmented/radio
   cards — **Through OpenBot** (Recommended badge; “Works on any network.
   Chats and files are encrypted…”) / **Private network** (“Tailscale or
   this Wi-Fi…”, “Tailscale found” state).

### 3.14 Updates (`SettingsUpdatesTab`)

One section **OpenBot updates**:
- Above the card: scheduled-restart alert (`Clock3`, “{name} scheduled an
  OpenBot update” / automatic variant + Cancel update), idle-restart alert
  (Install/Restart when idle, waiting-for list, **Restart now** confirm
  (`RotateCcw` icon) / Cancel), and a **What's new** outline button.
- Card row 1: “Version {version}” + track line (“Updates follow the Stable
  track.” / Early access) + status message (Checking the {track} track… /
  Downloading {target} · {progress} / {target} is ready… / up to date…)
  + primary action button (label from presentation: Check for updates /
  Download / Restart…; disabled “Updates unavailable” in unsupported builds).
- Switch “Early access” + `Badge` “May be unstable” (warning-light).
- Row “Restart OpenBot” (when idle-restart offered): description by mode +
  button **Install when idle** / **Restart when idle**.
- Switches: “Automatically download updates”, “Install updates
  automatically”, “Allow updates from server members”. On Host-Manager-
  managed Macs these collapse to a single “Managed by Host Manager” row.

### 3.15 Server Settings modal (`ServerSettingsModal`) — per-server settings

Opened from: sidebar topbar server name, server menus/context menus
(“Server settings”), rail Providers button (deep-links `providers`),
storage alerts (deep-links `storage`). Same shell (left nav + headed
content + SaveBarDock for dirty forms; crumb detail pages slide over a
section). **Nav order** (`NAV_SECTIONS`) with icons:

| Section | Nav label | Icon | Group |
|---|---|---|---|
| general | General | `Settings` | — |
| providers | Providers | `Sparkles` | — |
| personality | Personality | `Smile` | — |
| agents | Agent defaults | `Bot` | **Agents** |
| memory | Memory | `Brain` | Agents |
| vault | Vault | `KeyRound` | Agents |
| browser-profiles | Browser profiles | `AppWindow` | Agents |
| routines | Routines | `CalendarClock` | Agents |
| sites | Sites | `Globe2` | Agents |
| members | Members | `UsersRound` | **People** |
| roles | Permissions | `ShieldCheck` | People |
| audit | Audit log | `History` | People |
| storage | Storage | `HardDrive` | **Server** |
| google-apps | Google apps | `Blocks` | Server |
| updates | Updates | `RefreshCw` | Server |
| desktop | Remote desktop | `Monitor` | Server |
| import | Import | `Download` | Server |
| transfer | Transfer | `ArrowLeftRight` | Server |
| experimental | Experimental | `FlaskConical` | Server |

Row inventories worth recreating exactly (from `SECTION_ROWS` + section
components):

- **General**: Server name (text + save), Logo (upload/remove),
  remote-chat-content toggle, “Server key” (rotate; confirm “Change the
  server key?”), “Leave server” (confirm “Leave {name}?”), “Remove server”
  (confirm; hosted delete flow). Also publish toggle lives under Members.
- **Providers** (`ProviderSettingsPage`): search field; **Connected**
  section then **Other providers**; selecting a provider opens its detail
  (crumb back):
  - *Accounts*: “{count} of {max}. Each agent uses one account.” — pool
    strategy select, account rows (email/name, usage “{percent} left ·
    {window}”, remove-with-agents-migrate confirm, reset usage), **Add
    key** / sign-in actions.
  - *Sign-in*: per-account sign-in/connect (“Needs sign-in”/“Error”
    badges), disconnect confirm.
  - *API key*: Add key / Change key / Key saved states (provider-specific
    notes e.g. Codex/Claude/Gemini/Muse key-in-use texts).
  - *Runtime*: Version row (“{installed} · {available} is available”),
    **Use installed version** / **Use OpenBot's version**, **Update** /
    **Update all**, delete downloaded CLI (confirm), *Diagnostics*,
    endpoint-wait row, **Restart** action.
  - *Cache*: “Prompt cache” select (Provider default / 1 hour…),
    “Compact before the cache expires” switch.
  - *Context*: “Compact chats at” select (Claude Code default / model
    limit / token sizes).
  - *Claude Code*: “Use my Claude Code setup” switch.
  - *Suggestions*: “Suggest the next message” switch.
  - *Environment*: “Variables” editor — name/value rows (placeholder
    `VARIABLE_NAME`), “Sensitive” (keep secret) toggle per row, **Add
    variable**, Save/Discard, “Saved. {name} restarts when its current
    turns end.”
  - *Models*: search, show/hide per model (“Show {name} ({id}) in the
    model picker”), **Hide all / Show all / Reset to default**.
  - *Use*: “Default for new agents” switch (“New agents start with this
    provider.”) + per-provider “Use {name}”.
  - *Endpoints* (custom providers): list + add/edit/delete (confirm
    “Delete {name}”), disconnect = sign out on this computer/server.
- **Personality**: friendly/personality preset + custom instructions for
  agents on this server (`ServerPersonalitySetting`).
- **Agent defaults** (rows): Timezone select; Turn limit; Voice model
  section (server voice model + `GeminiLiveKeySetting` server key);
  Agent task limit; Media approval (agents list + credits mode);
  Automation (`agentSettings.automation.title`); New-chat behaviour
  (`agentSettings.agentNewChat.title`); Quick acknowledgement; Busy
  message mode; Commit co-author section. Crumb detail pages exist for
  sub-editors (`agents.crumb()`).
- **Memory**: Memory limit (`ServerMemoryLimitSetting`), Memory review
  (`ServerMemoryReviewSetting`), Skill learning, Browsing memory.
- **Vault**: secrets vault panels (`ServerVaultPanel`, crumb details).
- **Browser profiles**: profiles grid/panel (`ServerBrowserProfilesPanel`).
- **Routines**: routine feed defaults (`ServerRoutineFeedPanel`).
- **Sites**: hosted sites list (`SettingsHostedSitesTab`: open/delete,
  see-plans upsell).
- **Members**: publish toggle (“Publish server”), company sign-in (SSO /
  SCIM rows), members list (role edit, remove), invites (create
  admin/member, permanent?, revoke), owner transfer section.
- **Permissions (roles)**: role matrix + per-agent access
  (`ServerAgentAccessOptions`), crumb detail editor.
- **Audit log**: audit events list (`ServerAuditSection`).
- **Storage**: usage meter + files panel (`ServerStoragePanel`) +
  “Background processes” list (programs agents left running: name/agent,
  “Started {time}”, **Stop**).
- **Google apps**: limit + balance rows (`ServerGoogleAppsPanel`).
- **Updates** (server): host update panel (`ServerUpdatePanel`).
- **Remote desktop**: screen-recording permission rows + recheck
  (mirrors Computer Use), download-app action.
- **Import**: folder picker / Hermes import (`ServerImportPanel`, crumb
  detail), place varies local (“computer”) vs remote server.
- **Transfer**: export/import whole server (`ServerTransferPanel`).
- **Experimental**: “CRM” and “Email” enable toggles
  (`server.settings.experimentalCrm/Email`).

Availability is capability-gated per section (e.g. personality needs
`host-personality-v1`, prompt-cache needs `prompt-cache-ttl-v1`, default
provider needs `provider-default-v1` and a remote server; actions need
the server online or local). Unsupported sections render unavailable
states rather than disappearing from the nav list above — recreate the nav
always, gate the bodies.

---

## 4. New-agent creation page (`FirstAgentSetup`, `WorkspaceAgentSetup` wrapper)

Full main-pane page (replaces conversation). Wrapper resolves the creation
model (`resolveCreationModel`) and passes provider runtime/account data.

**Header** (`window-drag`): left = small live `AgentAvatar` + `<h1>` with
the live name (fallback “New agent”, `aria-live`); right = ghost **Cancel**
(only in `additional` mode — i.e. when ≥1 agent exists; Esc also cancels;
absent for the very first agent).

**Form** (top-to-bottom; `<h2>` sr-only: “Create your first agent” /
`additional`: “Create a new agent”):

1. **Live avatar** (large, centred, idle motion, pauses when page idle).
2. **Colour fieldset** (sr legend “Agent color”): row of swatch buttons:
   - First: **Automatic** (`agent.setup.colorAutomatic`) — swatch = the
     colour the seed auto-picks, `aria-pressed` when hue+colour both null.
   - Then the 17 `AVATAR_COLOR_CHOICES` in the order listed in §3.2
     (hues 0/30/55/100/150/185, preset sky, hue 215, preset navy,
     245/280/320, presets pink/wine/brown/sand/grey). Aria:
     “{colour} agent color”.
3. **Face fieldset** (sr legend “Agent face”): 12 face buttons
   (`FIRST_AGENT_FACES` order — shape/expression):
   1. cercle/attentif  2. squircle/curieux  3. triangle/neutre
   4. hexagone/surpris  5. carre/attentif  6. galet/curieux
   7. pentagone/neutre  8. capsule/attentif  9. losange/curieux
   10. nuage/surpris  11. squircle/neutre  12. cercle/curieux.
   Each button renders that face (eyeScale 1.25, staggered animation
   offset `index × 0.16`); aria “Agent face {n}”.
4. **Name** field (`Field` required): text input, `maxlength =
   INPUT_LIMITS.agentName`. Label “Name”.
5. **Purpose** field: textarea 2 rows, label “What should this agent help
   with?”, placeholder “Plan trips, compare options, or help with
   everyday work.”, invalid-state + `InstructionsLimit` counter/limit
   text under it.
6. **Model** — `ProviderModelPicker variant="field"` (aria “Agent model”)
   when model options exist: provider list/segment (provider logos +
   names), model list (name, badge/context), account chooser when
   `accountChoice` (admin + capability) with usage, reasoning-effort
   selector (`supportedReasoningEfforts`, default from the model option),
   and inline provider actions: runtime download (“Download {provider}” +
   progress + Cancel), Connect, **Add custom provider** / **Manage
   providers** (→ Server Settings → Providers). Default draft:
   provider `codex`, its default model, random face seed (1 of the 12),
   name fallback text, suggestion none.
7. Error line (`role="alert"`, source text) when creation failed.
8. **Create agent** submit button (full-width-ish `.first-agent-submit`),
   disabled until name non-empty and purpose within limit;
   loading label “Creating agent…”.

**Suggestions** (right column / below the form on narrow panes): heading
“Suggestions”, horizontal drag-scroll carousel (mouse-drag with momentum,
wheel scroll, edge fades). Cards in order (avatar animated always +
name `<strong>` + description `<small>`):

| # | Name | Description | Hue | Face seed |
|---|---|---|---|---|
| 1 | Inbox Helper | Drafts replies and keeps follow-ups from slipping. | 320 | squircle/curieux |
| 2 | Trip Planner | Compares options and builds practical itineraries. | 215 | triangle/neutre |
| 3 | Personal Organizer | Turns notes, errands, and tasks into a simple plan. | 55 | hexagone/surpris |
| 4 | Shopping Scout | Compares products, prices, and reviews before I buy. | 150 | carre/attentif |
| 5 | Writing Partner | Drafts messages and documents in a natural voice. | 30 | galet/curieux |
| 6 | Learning Coach | Explains difficult topics and builds study plans. | 245 | pentagone/neutre |

Selecting a card fills name + purpose (the `…purpose` strings in
`agent.setup.suggestion.*.purpose`), seed, hue, clears colour, keeps the
current provider/model. Manual edits keep `suggestionId` only while the
draft still matches the template exactly.

---

## 5. Agent conversation page (`ConversationView`)

`<main class="conversation-panel" aria-label="Conversation">` stack:
`MessageSelectionActions` (floating, on text selection) → drop overlay →
**Header** → notice → **Timeline** → **Composer** → side-thread overlay →
side panels (`ConversationPanels`: settings / browser / file preview /
side question / voice, docked right with resizable width, or overlay
scrim on narrow widths) → covered-voice strip → confirm dialogs
(fast-mode, unsaved-key).

### 5a. Header (`ConversationHeader`, `window-drag`)

Left group:
- **Title button** (`no-drag`): `AgentAvatar` + agent name `<h1>` +
  role title (truncated; hidden entirely when it would get < 4em).
  Click → agent settings right-panel; prepends on hover/focus. In a side
  thread it instead offers “Open main chat”.
- `Lock` icon next to the title when the agent's access is locked
  (tooltip = reason).
- **Threads header** (`ThreadHeader`, when threads exist): thread tabs
  (with running indicators) or a thread switcher, + **New thread** button
  and “Move to side panel” action. The title + selected thread tab share
  a `TabShape` underline.
Right group (`conversation-header-actions`):
- Pending-model badge (only when running vs next model differ):
  `Badge variant="info-light"`, `Clock3` + “After this turn”, tooltip
  “{running} finishes this turn. {next} starts with the next one.”
- **Model picker** (`ProviderModelPicker` compact): provider logo/name,
  model name, reasoning effort, account name (when different), fast-mode
  toggle (with confirm dialog: “Turn on fast mode?” — “Claude answers
  faster, but each token costs more…”). Disabled reason “Models are
  available after an agent CLI connects.”
- **Remote control** button (remote servers only): custom
  `RemoteDesktopIcon`, aria “Open remote control” / “Resume remote
  control”, active dot when a session is live; disabled when server not
  online/no session.
- **Pinned messages** button (when pins exist): opens the pins popover
  (jump to message / unpin; missing pin → toast “chat.pins.missing”).

### 5b. Timeline (between header and composer)

Message list (virtualised/grouped): user bubbles (own colour/bubble
style/backdrop from §3.2), agent replies with avatar, tool steps
(expandable when “Show agent steps” on), attachments/previews, approval/
question cards (`OpenWaits`), queue panel. Right side panels dock here.

### 5c. Composer (`ConversationComposer`)

Stack (top→bottom): error/sign-in/usage-limit notices, queue panel +
open-waits, reply preview (`ComposerReplyPreview`: “Replying to Agent” /
“Replying to your message” + cancel), attachments row (uploading =
{ name, progress “{sent} of {total}”, retry, remove }), speaking bar
(`SpeakingBar` when TTS is reading a reply), editor, toolbar.

**Editor** (`ComposerEditor`): rich text area; placeholder by state —
“Message {name}”, “Reply…”, “Type your answer”, “Complete provider setup
on your host to start” / “Connect to your host to start” /
“…host is asleep. Press a key or click to wake it” / “Waking the
server…” / “Complete agent CLI setup to start” / “Connecting…”.
Features: `@` mention picker (sections Agents / Files / Browser tabs /
Threads / “In messages”, badges Agent/File/Tab/Thread/Custom/…),
`/` skill + MCP picker, Tab-to-accept ghost suggestion (“Suggested
message… Press Tab to use it or Esc to remove it”, only idle, ready,
no reply/answer/edit/voice), paste/drag files, dictation live-text
insertion, save-hint line by shortcut mode (“Send (Enter). Shift+Enter
adds a new line.” etc.), busy-mode: while running, Enter steers
(providers that support it) or queues.

**Toolbar row** (`composer-toolbar`), left→right:
- **“+” Add button** (`ComposerAddMenu`, `Plus`, aria “Add to prompt”,
  opens upward): `File` “Attach files” · `Puzzle` “Use a skill” ·
  `CircleDot` “Teach a task” (browser-teach, when available) · separator ·
  `MessageCircleQuestionMark` “Side question” · `AudioLines` “Voice”
  (opens voice panel) · separator · `MessageCirclePlus` “New chat”
  (confirm dialog via `AgentNewChatDialog`; disabled while compacting).
- Right side (`composer-primary-actions`):
  1. **Context meter** (`ContextUsageMeter`, when known): “{percent}%
     full” ring/label; popover breakdown (System prompt / Messages /
     Tools / Tool calls and results / Skills and subagents / Memory
     files / Other, tokens “{used} of {total}”, auto-compact line,
     **Compact now** button, last-compaction line). Also hosts the
     compaction progress notice.
  2. Ghost **Cancel upload** (while importing).
  3. **Voice-call button** (`ComposerVoiceCallButton`) when a live voice
     conversation is available: `AudioLines` “Start voice conversation”
     (idle) → `X` “End voice conversation” (active class while in call).
     Sits left of the mic/send cluster; disabled while agent not ready.
  4. **Dictation + Send cluster** (`ComposerVoiceControls` +
     `ComposerSendControl`):
     - Idle: `Mic` “Create prompt with voice” (dictation button; spinner
       while preparing/requesting/transcribing; model-download % text).
     - Recording: the button **morphs** (`VoiceRecordingMorph`, goo
       filter) into a waveform fieldset: live level dots, elapsed time,
       countdown in the last 15s (warning tone last 10s, sr-only
       “Recording stops in {seconds} seconds.”), `X` “Cancel voice
       recording”, `Check` “Stop voice recording”; Enter (on page body)
       sends. 10-minute cap with notice.
     - **Send**: `ArrowUp` “Send message” (aria-keyshortcuts from send
       setting; `LoaderCircle` spinner while submitting) → while the
       agent runs it becomes the custom **StopIcon** (filled square)
       “Stop agent”. When answering a prompt: “Send answer” /
       “Send answers” / “Next question” variants.
- When a right panel covers the chat while recording, a portal strip
  (`CoveredVoiceRecording`) shows `Mic` + “Voice recording” + waveform +
  timer + `X`/`Check` at the edge.

Voice conversation itself (the `AudioLines` panel, not the composer mic)
has phases Starting/Listening/Thinking/Speaking/Muted/Not connected,
talk modes push-to-talk (talk key) vs open microphone, `Mic` mute,
interrupt — label set `conversation.voice.*`.

---

## 6. Top bar / window chrome

- **Electron frameless**: Windows/Linux main window `frame: false`;
  macOS `titleBarStyle: "hidden"` (chat window variants) / `"hiddenInset"`
  (main), `trafficLightPosition: WINDOW_BUTTON_INSET` — i.e. the **native
  macOS traffic lights are the only OS window buttons**, inset over the
  top-left of the rail/sidebar. **No renderer-drawn min/max/close buttons
  exist** — recreate drag regions, not buttons.
- Drag regions are elements with class `window-drag` (with `no-drag` on
  interactive children): sidebar topbar, conversation header, first-agent
  header, window-page headers (`PageHeader`), settings page header.
  CSS in `features/window/window.css` adds top padding to `.sidebar-topbar`
  when the rail is present (rail eats the traffic-light row on macOS;
  `data-top-row-history/toggle/update` flags from `WorkspaceFrame`
  control which top-row icons are expected so spacing matches whether
  back/forward, panel toggle, and update button render).
- In-window “title bars” per surface:
  - Sidebar topbar (§2a): server name/menu left; back/forward, update,
    `PanelLeft`, marketplace right.
  - Conversation header (§5a): agent title left; model picker, remote,
    pins right.
  - Settings shell: nav heading = tab title + description; modal close
    handled by the dialog shell (Esc / backdrop), page variant has a back
    crumb to the section title.
  - Rail pages (`PageHeader` in `WindowPageView`): page title (+actions)
    in the main pane when a rail page replaces the conversation.
- Detached surfaces reuse the same frame minus chrome: chat window
  (single agent, `document.title = agent name`, closes when agent
  deleted), email window, dashboard window (titles “Email”/“Dashboard”),
  secondary windows hide PageRail + sidebar.

---

## 7. Recreation checklist (minimum faithful set)

1. Frame: PageRail | (ServerRail-optional) | Sidebar | main; `frame:false`
   desktop, hidden titlebar + native traffic lights on mac. 88px compact
   sidebar; avatar-only compact mode.
2. Rail: logo (non-mac), `Bot` Agents, pinned-able pages in fixed order
   (`LayoutDashboard, Waypoints, ListChecks, CalendarClock, ChartArea,
   GalleryVerticalEnd, Sparkles, BriefcaseBusiness, Mail`) behind
   `Ellipsis` More with `Pin` checkboxes; bottom group = server-resources
   → usage rings → custom-agent usage → media credits → credits chip →
   `Store` → help (`CircleQuestionMark` menu §1b) → `Settings` (+update
   dot) → server switcher slot. Rail right-click hide/show.
3. Server switching: `ServerMark` (logoUrl | seeded `ServerPlushLogo`);
   menu-view server list + layout submenu (`PanelLeft` rail /
   `ChevronsUpDown` menu); rail-view draggable strip; `⌘1–9` switching;
   `ServerActionItems` order incl. mute durations and danger items gated
   by kind/role.
4. Sidebar: topbar (server menu, `ArrowLeft/Right`, `CircleFadingArrowUp`,
   `PanelLeft`, `Puzzle`) → search + `Filter` menu + `+` menu → All/
   Unread/folder tabs (+`SlidersHorizontal` edit) → Pinned → Needs you →
   Unread → folders/Unassigned/People → Hidden → Deleted channels →
   footer (alerts → promo deck → community → update island). Agent row
   anatomy + status-badge iconography (§2e) and context menu order.
5. Settings modal nav in the §3 order with group headings Account /
   This computer and exact icons; each tab's sections/rows as specified
   (esp. Appearance colour orders §3.2, Voice cards+sections §3.5,
   Dynamic Island §3.7, Agent Dock §3.8, Computer Use grants §3.9).
   Server Settings nav (§3.15) as the per-server twin, Providers
   deep-link from the rail.
6. New-agent page: live avatar → 1+17 colour swatches → 12 faces in
   order → Name → Purpose(+limit) → `ProviderModelPicker` field →
   Create; suggestions carousel with the 6 templates (§4).
7. Conversation: header (avatar+name+`Lock`, thread tabs, pending-model
   badge, compact model picker, remote, pins) → timeline → composer
   (`+` menu §5c, context meter, `AudioLines` call button, morphing
   `Mic` dictation, `ArrowUp`/stop send).

*Unverified-by-design areas (store-rendered panels — copy behaviour, not
static rows): Billing/Referral panels, Profile activity tiles, and the
inner bodies of several Server Settings sections (§3.11–3.15) are driven
by stores/APIs; labels above are from their i18n keys and component
structure, but exact row order inside those panels can vary with
account/plan state.*
