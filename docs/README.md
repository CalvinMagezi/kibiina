# Docs: where to start

Pick the line that sounds like you.

| You are | Read, in this order |
|---------|---------------------|
| Someone with a spare phone or laptop who wants to help test | `INSTALL.md`, then `LAB.md` |
| Putting Kibiina on a new machine, or adding a device to your circle | `ADD_A_DEVICE.md` |
| A maintainer deciding what to do next | `NEXT.md`, `OPEN_QUESTIONS.md`, `GAPS.md` |
| A new contributor | `../CONTRIBUTING.md`, `PRODUCT.md`, `ARCHITECTURE.md`, then the brief for your milestone in `briefs/` |
| A coding session (human or AI) picking this up cold | `../CLAUDE.md`, `HANDOVER.md`, `NEXT.md` |
| Reviewing the security | `THREAT_MODEL.md`, `RED-TEAM-2026-12.md`, `../SECURITY.md`, `adr/0006-*`, `../spec/` |
| Building an app on top | `CONSUMERS.md`, `IDEAS.md`, `ESTATE.md`, `../spec/README.md`, `../packages/kibiina-web` |
| Keeping an app's database on your own devices | `DATABASES.md`, `HUB.md` |
| Choosing where the app page and backups live | `HOSTING.md`, `HUB.md` |
| Cutting a release | `RELEASING.md` |
| Working on the Kibiina app | `app/PLAN.md`, `app/SCREENS.md`, `app/ENGINE_CONTRACT.md`, `app/DEPENDENCIES.md`, `app/DESKTOP_TOOLKIT.md`, `adr/0050-*` |

## What each file is

| File | What |
|------|------|
| `PRODUCT.md` | the problem, who it is for, the bar it must clear |
| `ESTATE.md` | the systems on a rural estate this will serve |
| `ARCHITECTURE.md` | the layers and who can see what |
| `PRIOR_ART.md` | what we borrow and what we skip |
| `BUILD_PLAN.md`, `briefs/` | the milestones, and one brief per build session |
| `TEST_PLAN.md` | every scenario, with an id |
| `LAB.md` | the device lab: tests that need real devices and people |
| `INSTALL.md` | getting the command onto a device, checking it, running the tests |
| `ANDROID.md` | the command in Termux and the browser app on an Android phone, step by step, with what to record |
| `ADD_A_DEVICE.md` | bringing a new device into a circle, step by step, with files instead of pasted codes |
| `LAB-RUN-1.md` | the first morning on real devices: commands, expected output, time budgets, where results go |
| `RELEASING.md` | how a release is made and what it does not yet promise |
| `HOSTING.md` | where the static page and the blind store can live |
| `DATABASES.md` | keeping an app's database in a circle, and bringing it up on another device |
| `HUB.md` | the hub: one command to serve a circle's sealed files to other devices, and how it stays safe on a poor road |
| `APP_DELIVERY.md` | hosting an app in a circle: signed releases, three roads, an installer that switches in one step and goes back, and the app served from the device's own storage (proposed, ADR-0033 to 0035) |
| `PILOT-UGANDA.md` | a plan for the first field pilot in Uganda: three candidates ranked, the numbers that would prove it, the risks, and what must be built or measured first |
| `LINK-BUDGET.md` | what a sync costs in bytes, time and shillings on weak and costly links, measured |
| `THREAT_MODEL.md` | what Kibiina does and does not protect |
| `RED-TEAM-2026-12.md` | an adversarial read of the code, ranked, with what was fixed and what is open |
| `GAPS.md`, `gaps/` | everything surprising we found, one file each, with its status |
| `OPEN_QUESTIONS.md` | decisions waiting on the maintainers, with defaults |
| `NEXT.md` | the ordered checklist of what to do next |
| `HANDOVER.md` | state of things for a session starting fresh |
| `adr/` | the decisions, one file each |
| `map/implementation-map.html` | a single page picture of the whole thing |
