# Open questions

Decisions that need a human, or facts nobody has yet. Each has a default so a
build session is never blocked: it proceeds on the default, says so, and
records the answer when it arrives. "Needed by" is the milestone that cannot
finish without the answer.

Owner: **C** is the maintainer. **B** is the build session.

| # | Question | Owner | Default if unanswered | Needed by |
|---|----------|-------|-----------------------|-----------|
| Q1 | Working name. Decided: Kibiina (ADR-0001). A Luganda speaker and a Runyoro speaker should still say it sounds natural. Registry searches are dropped (ADR-0007) | C | use Kibiina in brand and docs | M5 |
| Q2 | Recovery phrase length. Six words is 66 bits. Eight is 88. Do we also mix in a short passcode as a second factor. Applied by default in M4 (ADR-0014): eight words, no passcode. Still open: does the bookkeeping app insist on six | C and B | eight words, no second factor | M4, done unless the bookkeeping app objects |
| Q3 | First blind store: a Drive folder (already in use), an object bucket with a free tier, or WebDAV on the home laptop behind a tunnel | C and B | folder store for tests, pick for M5 after measuring from the farm | M5 |
| Q4 | Adopt p2panda for the log and sync, or write a minimal log (iroh-docs is out, see `docs/PRIOR_ART.md`) | B (spike) | the spike decides by the numbers in ADR-0003 | M0 |
| Q5 | Who is admin in the farm circle. Answered 2026-12-02: the owner is the default admin. The recovery member (paper card) is the only other admin power, so one lost laptop is recoverable. A second human admin stays optional (up to three, spec 02), not required | C | the owner is admin | done |
| Q6 | May the farm manager's iPad hold admin | C | no. Writer only | M5 |
| Q7 | Which phones do relatives with old records use, and can they open a link in a browser | C | assume an Android phone with Chrome and WhatsApp, and test one iPhone | M5 |
| Q8 | Data protection duties and erasure for records about people. Get local advice | C | store no customer personal data in pilots | before any customer data |
| Q9 | Read-only access for investors and partners: a signed export, a separate view circle, or checkpoints only | C and B | checkpoints and signed exports only | M7 |
| Q10 | Should a personal assistant app adopt this, and if so through which adapter | C | decide after the M3 dogfood week | M7 |
| Q11 | Coffee business: does the family server write into a circle, or does the circle only back up what the server holds | C | backup only | M7 |
| Q12 | Licence. Answered: dual MIT and Apache-2.0 (ADR-0011) | C | dual MIT and Apache-2.0 | done |
| Q13 | Who does the named internal security review before resident data goes in, and does it include an outsider | C | a team member who did not write the code, plus one outside reader if one can be found at no cost | before resident data |
| Q14 | Bookkeeping pilot: Android native binding first, or a PWA first | C | PWA first, to reuse the farm work | M7 |
| Q15 | Farm manager's iPad model and iOS version | C | assume a recent iPad on a current iOS; the probe will say | M5 |
| Q16 | Does the milking shed have Wi-Fi, and how reliable is the farm's connection | C | assume none in the shed, slow Wi-Fi at the house | M5 |
| Q17 | Where do the later records live (notebooks, phones, chat history, who holds them) | C | assume scattered; plan photo capture through relatives | M5 |
| Q18 | Generalise consumer names before the source is public. Answered: done, and a scan keeps it so (ADR-0011) | C | done | done |
| Q19 | Uptime of the home laptop and its connection | C and B | log uptime for two weeks with the lab protocol before relying on it | M5 |
| Q20 | A budget in time or money for anything that costs: a domain, a second host, a security review | C | none; everything stays free until a gate needs otherwise | M5 |
| Q21 | What do users see: "a kibiina" (the Luganda word for one group) or "a circle" (the English word). The code and specs say circle today | C | circle in code and specs, kibiina as the project name, decide after the farm pilot hears both aloud | M5 |
| Q22 | Which estate system is built first after the pilot farm, and when | C | none; plan only for the pilot farm, the bookkeeping app, coffee and the assistant app | M7 |
| Q23 | Where will the first always-on hub be (mains power and Wi-Fi) | C | the old laptop at home stands in | M5 |
| Q24 | Roughly how many sensors, and how often does each report, in the first two estate systems | C | one reading an hour per sensor in the log, raw kept at the hub | M7 |
| Q25 | How many staff devices in the first year, and are they personal or shared phones | C | personal phones, a few shared tablets | M5 |
| Q26 | Inventory: which phones, laptops and servers do we already own, and which are spare (`docs/LAB.md`) | C | Lab 0 starts with whatever is to hand | now |
| Q27 | Which small app is hosted first inside a circle (BRIEF-04, phase D) | C | a small internal tool, not the farm app, until the farm pilot has run | BRIEF-04 D |
| Q28 | How does a front end served from a hub get a secure context: a native shell, a certificate the devices trust, or the app run from the device itself | C and B | measure in Lab 0 first, and serve nothing from the hub until answered | BRIEF-04 D |
| Q29 | Where does an automated member's key live, and who holds the verifier's key | C | on a device we own (the hub or the maintainer's laptop), never in a cloud session or in a repository | BRIEF-04 E |
| Q30 | Budget for the first small hardware: sensors, a board, a cable | C | none (Q20). Salvage from spare devices is for learning only | BRIEF-04 F |
| Q31 | When does key delivery move to a hybrid with a post-quantum scheme, and who audits the implementation (G-059) | C and B | write the ADR and measure the cost now. Do not switch for the farm pilot. Decide before the estate holds anything that must stay private for years | before M7 |
| Q32 | How are released files signed: which offline key, which scheme (a hash-based signature such as SLH-DSA, or Ed25519 as the web bundle uses today, or both) and where the key lives (G-067, G-069) | C and B | proposed in ADR-0025: an offline Ed25519 key signs the checksums, the installer checks it, a post-quantum signature waits for the command to verify its own updates. Needs the maintainer's yes and a key ceremony. Until then, checksums only | RELEASING |
| Q33 | Hub access: one shared key per hub, or a key per device that the admin can revoke (G-082) | C and B | **Decided for the secure road (ADR-0023, proposed):** a key per device, the one the circle already records, and a roster that follows the circle. The plain road keeps one shared key. Revisit when browsers must reach a hub (G-146) | ADR-0021, ADR-0023 |
| Q34 | Who builds the gate book (the milk collection app) and in which repository. Kibiina cannot be piloted without an app (G-214) | C | no outside pilot starts until it is named. Reuse the farm app's recording screen | PILOT-UGANDA gate B |
| Q35 | Which collection point is the first outside pilot, who is the champion, and what language do the people speak | C | the one nearest the pilot farm whose leader loses nothing from transparency. Luganda | PILOT-UGANDA gate A |
| Q36 | Who pays for phones and data in the pilot | C | existing phones, and one data bundle per phone per quarter from the maintainers until week 8 | PILOT-UGANDA gate B |
| Q37 | May a pilot record hold anything that names a person (G-215) | C | supplier numbers only. Names stay on paper with the leader | PILOT-UGANDA gate B |
| Q38 | What does a farmer receive to check a total (G-211) | C and B | a paper slip at the gate and a weekly sheet. No SMS gateway | PILOT-UGANDA gate B |
| Q39 | Where the lab run's browser app and its shared place live: the keeper laptop behind a Tailscale Funnel name, a Cloudflare quick tunnel, or a rented host with a bucket (G-275, G-276). Hosting is the maintainer's to deploy (CLAUDE.md rule 10) | C | Tailscale Funnel on the keeper laptop for the lab. A quick tunnel only for a first throwaway run. Nothing real until a stable own origin and the signed-bundle check exist. Maintainer, 2026-12-09: no third party tunnel (neither Cloudflare nor Tailscale), look at a direct bridge. The road is still to be chosen | LAB-RUN-2 |

## How to answer one

Edit the row: put the answer in the Question column's follow-up note, change
"Default if unanswered" to "Decided: ...", and write an ADR if it changes the
spec. Do not delete rows.
