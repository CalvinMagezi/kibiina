// Put a finished file under a name that is never replaced. The same steps as
// crates/kibiina-sync/src/place.rs: a hard link and, where links are refused
// (Android and Termux, some shares, G-270), a claim and a rename. The narrow
// place where a frozen writer could still replace a name is G-293.
import { link, lstat, open, rename, rm } from "node:fs/promises";
import { basename, dirname, join } from "node:path";

const STALE_CLAIM_MS = 30_000;
const WAIT_FOR_WINNER_MS = 500;
const WAIT_STEP_MS = 10;

const found = (path) => lstat(path).catch(() => null);

/**
 * Give the file `tmp` the name `target`, unless `target` exists. True: the name
 * is ours. False: it was taken and nothing changed. The caller removes `tmp`
 * either way. Throws with code "EBUSY" when another writer is at work: send again.
 */
export async function placeNew(tmp, target) {
  try {
    await link(tmp, target);
    return true;
  } catch (e) {
    if (e.code === "EEXIST") return false;
    // Refused. A claim and a rename will say if the place can be written at all.
  }
  const claim = join(dirname(target), `.claim-${basename(target)}`);
  const stale = async () => {
    const s = await found(claim);
    return s !== null && Date.now() - s.mtimeMs > STALE_CLAIM_MS;
  };
  for (let turn = 0; turn < 3; turn++) {
    try {
      await (await open(claim, "wx")).close(); // exactly one caller can make it
    } catch (e) {
      if (e.code !== "EEXIST") throw e;
      if (!(await found(target)) && (await stale())) {
        await rm(claim, { force: true });
        continue;
      }
      for (let waited = 0; ; waited += WAIT_STEP_MS) {
        if (await found(target)) return false;
        if (!(await found(claim)) || waited >= WAIT_FOR_WINNER_MS) break;
        await new Promise((r) => setTimeout(r, WAIT_STEP_MS));
      }
      // Only an old claim is taken over: a young one is a writer at work.
      if (await stale()) await rm(claim, { force: true });
      else if (await found(claim)) break;
      continue;
    }
    try {
      // The name may have been taken between the first look and the claim.
      if (await found(target)) return false;
      await rename(tmp, target);
      return true;
    } finally {
      await rm(claim, { force: true });
    }
  }
  throw Object.assign(new Error("another writer is placing this name"), { code: "EBUSY" });
}
