# Field pilot plan: Uganda

Written 2026-12-06. A proposal, not a decision. Nothing here has run in the
field, and nothing in it changes the order set by ADR-0007: the pilot dairy farm
comes first, and an outside pilot starts only when the farm has earned it.

The two questions from `CLAUDE.md`, answered up front:

- **The problem.** People with little money keep records that other people's
  money depends on (milk delivered, savings paid in, debts owed) in one
  notebook or one phone. When it is lost, or someone changes it, there is no
  way back and no way to prove what was true.
- **The scale.** Unknown for the lead candidate, and that is the first thing to
  find out. The largest candidate (savings groups) reaches 42 percent of adults
  in Uganda, but it is also the riskiest. Section 3 says why we do not start
  there.

## 1. The short version

**Recommended first outside user: a small milk collection point** (a dairy
group or a private collector with 30 to 100 suppliers), reached through the
pilot farm's own neighbours, running a "gate book": the recorder writes each
delivery on a cheap Android phone at the gate with no signal, and the group's
leader sees the day's totals the next morning.

**Ranked:**

| Rank | Candidate | Verdict |
|------|-----------|---------|
| 1 | Milk collection point | Start with a one week visit and no code. Build the thinnest app only if the pain is real |
| 2 | Savings group (ekibiina) | Biggest reach and the name fits, but it handles money and the field already has a funded app. Try later, in shadow mode, beside the paper book, with no money moving through us |
| 3 | Five small founders using the bookkeeping assistant (`CONSUMERS.md`, item 2) | Low risk and already planned. It teaches us restore and cost, but it does not test the people we most want to serve |

Set aside for now: a clinic, a school, a trader's credit book, outreach data
collection (section 3.4).

**Where this plan pushes back on the project itself:**

1. **Kibiina is not an app, and no pilot can start without one.** The gate book
   lives in its own repository (`CLAUDE.md`, rule 9). Nobody owns it yet (Q34).
   This is the largest blocker, larger than any protocol gap.
2. **Nothing has run on a real phone.** The plan assumes the Galaxy A32 run
   (`docs/ANDROID.md`, `docs/LAB-RUN-1.md`) goes well. If it does not, this plan
   waits.
3. **The people at the bottom of the pyramid will not be in the circle.** In
   2023, 72 percent of Ugandan adults owned a phone, but only 67 percent in
   rural areas and 64 percent of women, and only 17 percent of rural adults had
   internet access. A UCC report for the third quarter of 2025 puts feature
   phones at 56 percent of devices and smartphones at 34 percent. A farmer
   delivering milk, or a member of a savings group, mostly holds a phone that
   cannot run Kibiina. They get a slip, a text or a spoken total, not a seat in
   the circle. So in this pilot **the value goes first to the record keeper and
   the group's leader, and only indirectly to the farmer.** That is a smaller
   claim than "the bottom of the pyramid", and the plan should say so. The
   farmer side is G-211.
4. **Kibiina cannot catch a lie at the moment it is told.** It stops a number
   being changed later and shows who wrote it. A recorder who writes 9 litres
   when the scale said 10 still gets a signed 9. The defence is a person: the
   farmer sees the scale, the recorder reads the number aloud, and a weekly
   statement is checked by the farmer. That is training and habit, not
   cryptography (G-214).
5. **We would enter a field that already has funded tools.** Emata, a dairy
   recording app, and Ensibuuko's offline savings group app both exist. We win
   only where they are weak: no licence fee, no company or server to die, data
   the group owns, and a restore from words. We do not win on features. Their
   own evidence says adoption fell when groups got no credit out of it and when
   only two people per group were trained. Our pilot must be built against those
   two failures (sections 6 and 7).
6. **Eight English words are a literacy and language barrier** (G-210). The
   recovery card is the thing that makes the whole promise true, and it is the
   least ready for a Luganda speaking family.

## 2. What we know, and from where

Read 2026-12-06. Check before quoting. Phone and price facts move.

| Fact | Figure | Source |
|------|--------|--------|
| Adults using savings groups (VSLA, ROSCA) | 42 percent in 2023, unchanged since 2018 | FinScope Uganda 2023 |
| Adults using mobile money | 64 percent in 2023, up from 56 percent | FinScope Uganda 2023 |
| Phone ownership, adults | 72 percent; urban 84, rural 67; men 80, women 64 | FinScope Uganda 2023 |
| Internet access, adults | 26 percent; urban 48, rural 17 | FinScope Uganda 2023 |
| Adults who have ever saved electronically | about 2 in 10 | FinScope Uganda 2023 |
| Adults who did not finish secondary school | 61 percent; women 68 percent had not gone beyond primary | FinScope Uganda 2023 |
| Devices on networks, Q3 2025 | 56.1 million; 34 percent smart, 56 percent feature, 10 percent basic | UCC report as reported by PC Tech Magazine |
| Active mobile internet subscriptions, Q3 2025 | 17.0 million, about 37 percent of 45.7 million active SIMs | the same |
| Mobile money tax | a 0.5 percent excise duty on cash withdrawals, on top of fees. The two big operators ask for 0.25 percent. Not changed as far as we read | Weetracker, June 2026 |
| Dairy recording today | Cooperatives wrote deliveries in notebooks, so turning them into payments took days and gave no history | UNCDF on Emata |
| Emata pilot | three cooperatives near Kampala, about 900 members, smartphones for entry, SMS to each farmer with quantity and amount owed. Few members owned smartphones. "Internet access is expensive" | Rabobank Foundation page on Emata |
| Savings group app lessons | 170 groups given one smartphone each. Groups liked "no-one can manipulate the records" and that a lost phone is not lost records. Problems: connectivity to upload, no power to charge, phones damaged or personalised, training stopped at two members per group, groups unwilling to pay the licence for record keeping alone, use fell without credit | Mercy Corps write up of the Ensibuuko pilot |
| Price of data | UGX 5,000 for a 1 GB to 1.5 GB bundle without expiry, May 2026 | `LINK-BUDGET.md` |

**What we do not know, and must find out before any build:**

- How many collection points or small dairy groups there are, and how many have
  the problem. Without that number, "scale" is a guess. The discovery week
  produces a first count for one district.
- Whether the notebook is the real pain, or whether the pain is payment delay,
  price disputes or the buyer's own books. If it is not the record, Kibiina is
  the wrong tool and we stop.
- What the registration and duties are for a small group that stores names and
  quantities of milk under the Data Protection and Privacy Act 2019. The
  regulator has pursued unregistered entities, but we could not confirm what it
  asks of a small group. This needs local advice (Q8, G-215).
- Where the pilot farm sits, which language the people speak and whether the
  shed has any signal (Q15 to Q17 in `OPEN_QUESTIONS.md`).

## 3. Candidates

How they score. "Fit" is how much of what Kibiina actually gives (offline
writes, who wrote it, tamper evidence, restore from words, no server) is the
thing the user needs.

| | Milk collection point | Savings group | Bookkeeping founders |
|--|----------------------|---------------|----------------------|
| Problem is sharp and measurable | High: litres and money, weekly | High: shares and loans, every meeting | Medium: backup and handover |
| Fit to what Kibiina gives | High | Medium (see 3.2) | Medium |
| Reach (people served by the pattern) | Unknown. Reuses for coffee and produce buying at a gate | Very high: 42 percent of adults | Small, by design |
| Risk if we get it wrong | Medium: pay disputes | High: members' savings | Low |
| Ready to start | Needs an app and a champion | Needs a simpler app than any we have | App exists in its own repo |
| Reaches the people we most want to | Partly: the record keeper and group leader | Partly, with one phone per group | No |
| Distance from us | Close if the pilot farm is nearby | Far | Close |

### 3.1 Milk collection point (rank 1)

- **The problem.** A farmer brings milk twice a day. The recorder writes the
  litres, and sometimes quality, in a notebook. At the end of the pay period
  someone totals each farmer's page by hand, which took days at the groups
  Emata first worked with. The notebook can be lost, can be changed, and nobody
  can show a farmer or a buyer that a number is the one first written.
- **What they use today (assumed, to confirm in the visit).** A notebook, a
  calculator, WhatsApp for questions and mobile money for pay. Some use Excel on
  the leader's phone or laptop, or a funded app.
- **What Kibiina changes.** The recorder's phone writes offline at the gate.
  Totals reach the leader's phone by the next morning when the recorder passes a
  signal. Each line shows who wrote it and cannot be edited, only corrected by a
  new line that points at the old one. A lost phone is a new phone and eight
  words, not a lost season. A buyer or lender can be shown a signed checkpoint
  of the totals (spec 08).
- **What it does not change.** The farmer still has to trust the recorder at the
  gate (G-214), and still needs a way to check (G-211).
- **Why first.** It reuses what the pilot farm already needs: event kinds like
  `milk_sale`, roles like writer and admin, offline writes, a restore. A
  collection point adds one new kind (a delivery by a supplier number) and a
  coordinator. The same "weigh and write at the gate" app also fits the family
  coffee business (`CONSUMERS.md`, item 3) and any produce buying point, so the
  app is reused, not thrown away. It is the nearest thing to the pilot farm that
  tests a second party.
- **Why not yet.** ADR-0007 kills generalising if the farm app is not on this
  layer 90 days after M5. The farm must run first. The discovery week is cheap
  and can run in parallel. The build waits for the farm gate (section 5.2).

### 3.2 Savings group, ekibiina (rank 2)

The project is named for this, and 42 percent of adults is the largest reach on
the list. That makes it the most tempting, and the plan pushes back on it.

- **The problem.** A group of 15 to 30 saves each week, lends from the pot, and
  shares out at the end of the cycle. The record is a passbook per member and a
  ledger the secretary keeps, with a cash box that has several keys. Errors,
  crossings out, a lost ledger and a disputed share-out are the risks.
- **What Kibiina changes.** The ledger survives a lost phone, each line shows
  the secretary or treasurer who wrote it, and nothing is quietly rewritten.
- **Why second, not first.**
  - **It handles money, and we have no outside review.** `IDEAS.md` already says
    not ready for money records. Q13 (a named security review) is not done.
  - **A group usually has one phone, and that is a circle of one.** With one
    shared phone, Kibiina reduces to an encrypted backup with a restore, not a
    shared history (G-212). Real value needs at least three devices in the group:
    treasurer, secretary and chair.
  - **The field's own evidence.** Groups used the Ensibuuko app but would not pay
    for better record keeping alone, and use fell without credit. Our value to
    a group is not credit either, so we should not expect strong pull.
  - **The interesting hypothesis is the lender.** A bank or microfinance lender
    distrusts self-reported records and prefers a field visit. A signed
    checkpoint that a lender holds (spec 08, Q9) could let a group show its
    history without a visit. That is the thing the other app needed a lending
    licence to get. It is a hypothesis. Test it with one lender before we build
    for it.
- **How to try it safely.** Three groups, a shadow ledger beside the paper book,
  no money moves through the app, the paper stays the truth, and each meeting
  ends with a read-back of the totals. Do this after the collection point and
  after Q13.

### 3.3 Five small founders using the bookkeeping assistant (rank 3)

Already item 2 in `CONSUMERS.md`: five startups for two months, a cost target of
about five dollars per user per month. It gives us a second real circle (the
API cannot be called stable before two, `PRODUCT.md`) and tests restore and cost
with people who are comfortable with phones. But those users never meet this
layer and are not the bottom of the pyramid. It is worth running because it is
cheap and already planned, not because it answers the question this document
asks.

### 3.4 Set aside, and why

| Idea | Why not now |
|------|-------------|
| A clinic | Health records are the most sensitive class. No outside review, erasure and consent are open (G-009, Q8), and existing health systems have donors and training behind them. A wrong dose in a record is not a farm problem |
| A school | Fees are money, pupils are children, and the records change rarely. The pain is low, and a head teacher is a single point of adoption |
| A trader's credit book | One phone, one writer. The value is a backup, which a chat backup partly gives. It also holds customers' debts, which are personal data |
| Outreach data collection | Free tools such as ODK and KoboToolbox already do this well. We would add little |

## 4. The recommended pilot: the gate book

### 4.1 Who and what

One collection point with 30 to 100 suppliers, one recorder, one leader, one
person who holds the recovery card. Pick it by the discovery week, not before.
The group's leader must be someone who loses nothing from transparency. If the
person who benefits from opacity is the decider, the pilot fails however good
the software is.

| Member | Device | Role | Notes |
|--------|--------|------|-------|
| Recorder (and two trained spares) | cheap Android, installed as an app | writer | Records deliveries at the gate. Needs power through the day |
| Group leader | own phone | admin | Sees totals. Holds the second recovery card |
| Coordinator or bookkeeper | own phone or a laptop | writer for corrections | Makes the weekly statement |
| Home replica | the old laptop or a hub | writer, never used | A full copy off site (`ESTATE.md`, hub). Optional in the first weeks |
| Farmers | paper slip, SMS or a spoken total | not members | Section 6 and G-211 |

### 4.2 Phases

Weeks are counted from the day the first recorder uses the app.

| Phase | When | What happens | Paper is... |
|-------|------|--------------|-------------|
| Discovery | two weeks before, no code | Visit, sit at the gate for three days, copy the notebook, time deliveries with a stopwatch, count disputes and late pays, count points in the district | the only record |
| Shadow | weeks 1 to 4 | The recorder writes both. A weekly check compares the two | the truth |
| Switch | weeks 5 to 12 | The app is the record. Paper is a backup the leader may stop asking for | a backup |
| Decision | week 13 | Keep, change or stop, against section 4.3 | optional |

### 4.3 Success, with numbers

Targets are proposals. The baseline comes from the discovery week, so every
"better than paper" claim is measured, not assumed.

| Measure | Target | How measured | When |
|---------|--------|--------------|------|
| Coverage | every delivery is in the circle on at least 95 percent of days | count against the recorder's tally | weeks 9 to 12 |
| Accuracy | fewer than 1 line in 100 differs from paper in the shadow weeks, and none unexplained by week 4 | the weekly check | weeks 1 to 4 |
| Speed | median time to record a delivery no slower than paper, with a goal of 15 seconds | stopwatch on 30 deliveries per phase | weeks 1, 4, 8 |
| Freshness | the leader sees yesterday's totals by 9 in the morning on 90 percent of days | status of the leader's device | weeks 5 to 12 |
| Recovery | a new phone has the full history within 30 minutes, run by someone who did not build it, twice (week 2 and week 8) | S52 and S53 with the real card holder | weeks 2, 8 |
| Data | no more than 25 MB per phone per month | the phone's own data use screen | weekly |
| Battery | the recorder ends a shift with at least 30 percent | a note each day | weeks 1 to 4 |
| Disputes | fewer disputes at pay time than the baseline, and the leader can settle each from the record | count, and ask five farmers if they trust the number | weeks 5 to 12 |
| Stays when we step back | after week 8 we stop paying for data. The group still records every day for four more weeks | count | weeks 9 to 12 |
| Team time | at most 4 hours a week of our time after week 4 (`PRODUCT.md`: under a day a week) | a log | weeks 5 to 12 |

**Stop or change if:**

- the discovery week finds no real pain (notebooks are safe, disputes are rare),
- a recorded delivery is lost for any reason (stop, fix, say so to the group),
- the recorder is more than 50 percent slower than paper after two weeks of use
  and no screen change fixes it,
- the leader will not use the totals, or the group's decider does not want them,
- recording needs a signal at the gate and there is none (design for offline
  was the point, so this means the app, not the place, is wrong).

## 5. What we must build or measure first

### 5.1 Measure first (cheap, mostly on a phone we already own)

Run these on the Galaxy A32 and write results to `lab-results/`, ahead of any
build. All but the last are already scenarios or gaps.

1. Lab run 1 as planned (`docs/LAB-RUN-1.md`).
2. **Open time at pilot volume.** Sixty suppliers twice a day is 120 records a
   day and about 44,000 a year. At the recorded slowed browser figure of 8.1 s for
   20,000 records, a year is about 18 s by straight scaling, and the one minute
   stop number of ADR-0008 is passed in roughly two years. A pilot of six months
   is safe. "Decades" needs a yearly archive (G-213, G-037). That is an estimate
   to check on the phone (S48).
3. Argon2 cost on the oldest phone (G-036), battery cost of a full shift, and the
   install and offline test from Chrome with the page added to the home screen
   (G-120, S41, S44).
4. A phone with the wrong date, because cheap phones lose it. A far future date
   won every "latest" rule for good (G-136). Kept files no longer follow the date (ADR-0042). App records must name what they correct.
5. **S49 with real people** for join (10 minutes, 4 of 5) on Android, using a file
   or QR and not a typed code. A request code is about 2,400 characters (G-072).
6. **S53 in Luganda.** Someone who was not at setup restores from the card.

### 5.2 Gates

| Gate | Opens when |
|------|------------|
| A: start the discovery week | now. It needs a champion (Q35), not code |
| B: start the shadow weeks | Lab run 1 passes on the A32, the gate book exists (Q34), S49 and S53 pass on Android with the words handled (G-210), Q8 advice is in hand (G-215), and the pilot farm has recorded for at least four weeks without loss |
| C: switch from shadow to the app | the shadow accuracy target holds for four weeks |
| D: step back | week 9, to test whether the group keeps going alone |

### 5.3 Build, in order, and where it lives

| # | What | Where | Why |
|---|------|-------|-----|
| 1 | The gate book: pick a supplier by number, enter litres, see today's total, a leader view of totals by supplier and by day, a CSV export | its own repository, not this one | Without it there is no pilot (G-214) |
| 2 | Data used shown in the app, and wifi only mode (G-157) | `packages/kibiina-web` and the app | The measure in 4.3 and the control the recorder needs |
| 3 | A farmer statement: a short signed total a farmer or buyer can be shown as text or an image over WhatsApp, or read aloud | design note first (Q9, Q38, G-211) | The part of the value the farmer actually sees |
| 4 | A recovery card the family can read: a QR plus two person custody, or a word list in the local language (ADR-0014, "Revisit") | ADR first | G-210 |
| 5 | A yearly archive and fresh book | `docs/` design, then code | G-213 |
| 6 | A person field on each record for shared phones | app convention, not the protocol (ADR-0004) | G-212 |

Do not build: SMS or USSD gateways, any mobile money integration, any hosted
service of ours, any dashboard for outsiders. They either break principle 3
("no money in the loop") or add a server we must run.

## 6. Cost to run, on cheap phones and costly data

All shilling figures use UGX 5 per MB (range 2 to 10), from `LINK-BUDGET.md`.
The byte figures below are **estimates stretched from that page's modelled
day**, which was before G-151 fixed the idle listing, so they are an upper
bound. The pilot measures the real figures (4.3).

| Item | Estimate | Note |
|------|----------|------|
| Recorder's sync, a month | about 20 MB, so UGX 100 (UGX 40 to 200) | 120 records a day is about 28 KB of new payload. The rest is headers and listing |
| Leader's sync, a month | about 10 MB, so UGX 50 | read only |
| A 1 GB no-expiry bundle (UGX 5,000) | covers a recorder for many months at that rate | so money is not the problem. Finishing a sync is (G-153, G-158) |
| A photo of the paper register once a week, in the shadow weeks | 300 KB, UGX 1.6 | the comparison evidence |
| Store on a free tier, or the old laptop | UGX 0 | Q3 is still open |
| Phones | use what exists first (ADR-0010) | price a spare cheap Android locally before anyone buys one. We have not priced it |
| Charging | a power bank for the recorder | price locally. Power is the Ensibuuko groups' stated problem |
| **Our time** | the largest cost | two visits a week for four weeks, then one. Count it, since Q20 sets no cash budget |

The cost that decides success is not data. It is the recorder's time at the
gate. If a delivery takes longer than paper, the queue builds and the recorder
goes back to the notebook within a week.

## 7. Mobile money and airtime

- **Kibiina moves no money, and the pilot must not change that.** The farmer is
  paid by mobile money or cash as today. The record holds an amount owed, and an
  optional free text reference to the payment so the leader can reconcile.
- **Fees.** Cash out costs the farmer the operator's fee plus the 0.5 percent
  excise on withdrawal. If the group pays many small amounts, that cost is real,
  and moving to fewer, larger pays (a weekly or fortnightly pay with a clean
  statement) saves farmers money. That is a benefit only an honest record makes
  possible, and it is worth measuring in the baseline. We do not recommend a pay
  cycle. The group decides.
- **Airtime and data.** In the pilot we provision the recorder and the leader
  with a data bundle, and say so openly, so cost is not the reason it works or
  fails. After week 8 the group pays, as a test. If they will not pay UGX 100 a
  month for it, that is the answer we need.
- **Feature phone farmers.** The channel that reaches them is an SMS or a
  spoken total. Emata texts each farmer the quantity and the amount owed. We will not build a gateway
  (section 5.3). The pilot gives each farmer a paper slip with the day's total,
  and a weekly sheet. Whether a group would pay for SMS is a question for the
  discovery week, and the answer may be a partnership, not a feature.
- **Scams.** The eight words are the same shape as a mobile money PIN, and
  people already learn never to give those out. Teach it the same way: nobody,
  including us, ever asks for them.

## 8. Training and low literacy

- **Train three, not two.** The savings group evidence says that when two
  trained people miss a meeting, the group cannot use the app. The recorder, a
  spare, and the leader.
- **Thirty minutes at the gate, on real deliveries**, then a short visit on
  day 1, day 3 and day 7. Three jobs only: record a delivery, check the total,
  sync. Nothing else is on the screen.
- **Numbers and pictures first.** Supplier by number and first name. Big
  buttons. The confirm screen shows the litres in large digits. Words in the
  local language, written or checked by a native speaker and tested aloud
  (Q1, Q21).
- **See it, say it, save it.** The recorder reads the number aloud while the
  farmer sees the scale. This is the practical defence for G-214.
- **No typing of long things.** Joining uses a file, a QR or a WhatsApp share,
  not a typed code. The recovery words are the exception that cannot be
  avoided, so the card is for the leader's family, and the restore is run as a
  drill, not explained (G-033, S53).
- **Language of the recovery card.** The word list is English (BIP-39). A family
  that does not read English cannot restore. A local language list or a QR card
  with two people in custody is the likely answer (ADR-0014, "Revisit").
- **A one page picture card** stays in the shed: what to do on a lost phone, a
  flat battery, no signal, a wrong total.
- **Support.** One person named, one phone number, answered within a day. We
  log every call, since each call is a gap (`GAPS.md`).

## 9. Risks

| Risk | What happens | What we do |
|------|--------------|------------|
| Lost, broken or stolen phone | Unsent records on it are gone. An unlocked thief reads everything it holds and can write as that device until removed (`THREAT_MODEL.md`) | Sync daily. Screen lock on the phone. Admin removes the device. The restore drill twice. Unsent records and photos show as a health risk (ADR-0022) |
| Power | A flat phone at the gate means paper. The Ensibuuko groups named it | Power bank. Paper stays for four weeks. A morning charge is a task on the picture card |
| Shared phones | Kibiina names the device, not the person. Two recorders on one phone look like one author (G-212) | Prefer one phone per recorder. If shared, a person field in the record and a rule that each shift names who is recording |
| Wrong date | A phone that loses its date can win any app rule that trusts dates (G-136, fixed for kept files by ADR-0042) | Set date and time to automatic. Check in the weekly visit |
| Storage eviction | The browser may drop data for an app not opened for days (S41) | Install it to the home screen, ask the browser to keep it, sync daily, and check on the first open after a gap |
| No signal for days | Totals do not reach the leader | Offline is the design. Carry a file by hand. Measure freshness (4.3) |
| Scam on the words | Someone asks the family for the words | Section 7. Words go to the leader's family only, never typed into a chat |
| A lie at the gate | A signed wrong number | G-214. Read back, a slip for the farmer, a weekly farmer check |
| The decider does not want transparency | The pilot is a gift nobody uses | Pick the group by the leader. Stop if so (4.3) |
| Double work | Two books are tiring | Four weeks only. A hard date for switching |
| Personal data | Names, quantities and pay of identifiable people | Supplier numbers in the circle, names on paper with the leader. Local advice and the registration question first (Q8, G-215) |
| A funded app arrives in the same village | Our users are asked to switch | Export to CSV so no one is locked in. A group that leaves with its data is a good outcome |
| Our time | The pilot eats the farm work | Count it. Gate B needs the farm to have run first |

## 10. Decisions and questions

These are added to `OPEN_QUESTIONS.md` with defaults, so nothing waits.

| # | Question | Default |
|---|----------|---------|
| Q34 | Who builds the gate book, and in which repository | no outside pilot starts until it is named. Reuse the farm app's recording screen |
| Q35 | Which collection point, who is the champion, and what language | the one nearest the pilot farm that has a leader who loses nothing from transparency. Luganda |
| Q36 | Who pays for the phones and data in the pilot | existing phones, and one data bundle per phone per quarter from the maintainers, until week 8 |
| Q37 | May a record hold anything that names a person | supplier numbers only. Names stay on paper with the leader |
| Q38 | What does a farmer receive | a paper slip at the gate and a weekly sheet. No SMS gateway |

## 11. What to do this week

1. Read the Lab run 1 results. If the A32 fails, change this plan, not the lab.
2. Pick the champion and the collection point (Q35), and book the discovery
   visit. No code is needed for this.
3. Name an owner for the gate book (Q34).
4. Ask for local legal advice on the Data Protection and Privacy Act (Q8).
5. Take gaps G-210 to G-215 to the next maintainer check in.

## Sources

Read 2026-12-06.

- FinScope Uganda 2023 findings summary: https://www.developmentaid.org/api/frontend/cms/file/2024/07/FinScope-Uganda-2023-Findings-Summary.pdf
- UCC third quarter 2025 report, as reported: https://pctechmag.com/2025/12/ucc-report-ugandas-digital-footprint-grows-modestly-in-q3-2025/
- Mobile money tax, Weetracker, June 2026: https://weetracker.com/2026/06/04/uganda-cash-withdrawal-limits-digital-payments/
- UNCDF on Emata: https://www.uncdf.org/article/4075/emata-digitizing-milk-collection-data-for-efficiency-and-transparency
- Rabobank Foundation on Emata: https://www.rabobank.nl/en/about-us/rabofoundation/project/011098567/ugandan-milk-coops-thrive-with-help-from-an-app
- Mercy Corps on digitising savings groups in Uganda: https://medium.com/mercy-corps-economic-opportunities/digitizing-savings-groups-opportunities-and-challenges-from-uganda-2e4631110ecd
- Uganda Data Protection and Privacy Act, 2019: https://ulii.org/akn/ug/act/2019/9/eng@2019-05-03/source
- Inside this repository: `PRODUCT.md`, `CONSUMERS.md`, `IDEAS.md`, `ESTATE.md`, `LINK-BUDGET.md`, `THREAT_MODEL.md`, `ANDROID.md`, `LAB-RUN-1.md`, ADR-0007, ADR-0014, ADR-0022.

Not legal advice, and not a market study. The figures are only as good as the
sources above, and the plan's first job is to replace the guesses with a visit.
