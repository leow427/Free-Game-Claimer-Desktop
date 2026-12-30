// Runs the ordinary app against the fake store and counts how often it did what it should:
//   npm run fake-store -- --on-this-screen [rounds] [--long] [--app <a lootnap program>] [--part 1/3] [how a case's name starts]
// It brings windows to the front again and again, so without that word it runs on GitHub's machines only.
// docs/claiming.md says what it shows on the screen and what it cannot tell.

import { execFileSync } from "node:child_process";
import { lookup } from "node:dns/promises";
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { dirname, join, relative } from "node:path";
import { parseArgs } from "node:util";
import { App, stopAll } from "./app.mjs";
import { makeCertificate } from "./certificate.mjs";
import { epic } from "./epic.mjs";
import { fab } from "./fab.mjs";
import { gog } from "./gog.mjs";
import { inbox } from "./inbox.mjs";
import { indieGala } from "./indiegala.mjs";
import { prime } from "./prime.mjs";
import { startServer } from "./server.mjs";
import { ACCOUNT, captchaSites } from "./sign-in.mjs";
import { steam } from "./steam.mjs";
import { wayIn } from "./way-in/index.mjs";

// On somebody's own screen one after another: nobody wants a crowd of windows there.
const AT_ONCE = process.env.CI ? Math.min(8, availableParallelism()) : 1;
const STORE_IDS = ["epic", "fab", "steam", "gog", "indiegala", "prime"];

const { values: options, positionals } = parseArgs({
    allowPositionals: true,
    options: { long: { type: "boolean" }, app: { type: "string" }, hosts: { type: "boolean" }, part: { type: "string" }, "on-this-screen": { type: "boolean" } },
});
const rounds = Number(positionals.find((word) => /^\d+$/.test(word)) ?? 1);
const wanted = positionals.find((word) => !/^\d+$/.test(word));

const root = join(import.meta.dirname, "..");
const work = join(root, "target", `fake-store-${process.pid}`);
const certificate = makeCertificate();
const files = readdirSync(join(import.meta.dirname, "cases")).filter((name) => name.endsWith(".mjs"));
const cases = (await Promise.all(files.map((name) => import(`./cases/${name}`)))).flatMap((file) => file.cases);
const asked = cases.filter(({ isElsewhere }) => !isElsewhere).filter(({ name, isLong }) => (wanted ? name.startsWith(wanted) : options.long || !isLong));
// The slowest first, so that a round is over sooner, and each of several machines gets its share of them.
const slowestFirst = asked.toSorted((one, other) => Boolean(other.isLong) - Boolean(one.isLong) || Boolean(other.isSlow) - Boolean(one.isSlow));
const [part, parts] = (options.part ?? "1/1").split("/").map(Number);
const chosen = slowestFirst.filter((_, number) => number % parts === part - 1);

function buildApp() {
    execFileSync(process.execPath, [join(root, "scripts", "bundle.mjs")], { cwd: root, stdio: "inherit" });
    // Not target/debug: the owner may be running that one.
    const target = join(root, "target", "fake-store");
    execFileSync("cargo", ["build", "--locked", "--target-dir", target], { cwd: root, stdio: "inherit" });
    return join(target, "debug", process.platform === "win32" ? "lootnap.exe" : "lootnap");
}

/** What no case may end with, whatever it is about. */
function checkAlways(store, server, app, asksNobody) {
    const paid = [...store.games, ...store.steamGames, ...store.fabAssets].filter(({ price }) => price).map(({ slug }) => slug);
    const said = app.output + JSON.stringify(app.stored());
    const unknown = [...server.refused].filter((host) => !wayIn.isOwnHost?.(host));
    const secrets = Object.values(ACCOUNT).filter((secret) => said.includes(secret));
    const wrong = [
        [store.orders.some((slug) => paid.includes(slug)), "a paid order was made"],
        [store.clicks.some(({ label }) => label !== "Add to library"), `clicked in the checkout: ${store.clicks.map(({ label }) => label)}`],
        [new Set(store.orders).size !== store.orders.length, `ordered twice: ${store.orders}`],
        [secrets.length > 0, `in the output or the storage: ${secrets}`],
        [server.requests.length === 0 && !asksNobody, "nothing reached the fake store"],
        [server.errors.length > 0, `the fake store failed: ${server.errors}`],
        [unknown.length > 0, `the fake store does not play ${unknown.join(", ")}`],
    ].filter(([isWrong]) => isWrong).map(([, why]) => why);
    if (wrong.length > 0) throw new Error(wrong.join("; "));
}

/** What the fake stores have and what became of it. Each store's file says what it reads of this. */
const newStore = () => ({
    games: [], fabAssets: [], hasFabTerms: true, fabAdded: [], freebies: [], steamGames: [], giveaway: null, offers: [],
    signedIn: new Set(STORE_IDS), captchaAt: new Set(), library: new Set(), orders: [], clicks: [], reports: [],
});

const sitesOf = (store) => ({ ...epic(store), ...fab(store), ...steam(store), ...gog(store), ...indieGala(store), ...prime(store), ...inbox(store), ...captchaSites });

/** On a machine of its own the real stores are blocked (fake-store.yml), so that a way in that fails leads nowhere. */
async function refuseRealStores() {
    for (const host of Object.keys(sitesOf(newStore()))) {
        const addresses = await lookup(host, { all: true });
        if (addresses.some(({ address }) => !["127.0.0.1", "::1"].includes(address))) throw new Error(`the real ${host} is within reach`);
    }
}

/** A case with `asksNobody` is about a store that is not asked, so no request is right there. */
async function play(program, { name, play, isLong, asksNobody }, number) {
    const store = newStore();
    const server = await startServer(certificate, sitesOf(store));
    const app = await App.make({ program, work, number, server, isLong });
    const since = Date.now();
    const report = join(root, "target", "fake-store-failed", `${name.replaceAll(/[^\w]+/g, "-")}-${number}`);
    let reason = null;
    let screen = "";
    try {
        await play({ store, app, server });
    } catch (error) {
        const { actual, expected, generatedMessage } = error;
        screen = await app.user.describe();
        await app.picture(`${report}.png`);
        reason = expected === undefined || generatedMessage === false ? error.message : `expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`;
    }
    await app.stop();
    server.stop();
    try {
        checkAlways(store, server, app, asksNobody);
    } catch (error) {
        reason = reason ? `${reason}; ${error.message}` : error.message;
    }
    const seconds = Math.round((Date.now() - since) / 1000);
    if (reason) {
        const requests = server.requests.map(({ at, method, host, path }) => `${new Date(at).toISOString()} ${method} ${host}${path}`);
        mkdirSync(dirname(report), { recursive: true });
        writeFileSync(`${report}.log`, `${reason}\n\n${app.output}\n${screen}\n\nRequests\n${requests.join("\n")}\n`);
        reason += ` (${relative(root, report)}.log)`;
    }
    await app.remove();
    console.log(`${reason ? "FAILED" : "ok    "} ${name}, ${seconds} s${reason ? `: ${reason}` : ""}`);
    return { name, seconds, reason };
}

/**
 * macOS lets no library into a signed release, which would then look for the real stores and is found out only at its end.
 * This command opens no page.
 */
async function checkWayIn(program) {
    const app = await App.make({ program, work, number: "way-in", server: { port: 0 } });
    await app.start(["log"]).ended;
    await app.stop();
    await app.remove();
}

process.on("exit", () => {
    stopAll();
    wayIn?.leave?.();
    try {
        rmSync(work, { recursive: true, force: true, maxRetries: 3 });
    } catch ({ code }) {
        console.error(`still in use: ${work} (${code})`);
    }
});
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => process.exit(130));

if (options.hosts) {
    // Lines for the hosts file of a machine that is only there for this.
    for (const host of Object.keys(sitesOf(newStore()))) console.log(`127.0.0.1 ${host}\n::1 ${host}`);
    process.exit();
}
if (process.env.CI) {
    await refuseRealStores();
} else if (!options["on-this-screen"]) {
    throw new Error("this opens many windows on this screen and brings them to the front. If that is fine, add --on-this-screen");
}
if (asked.length === 0) throw new Error(`no case starts with "${wanted}"`);
if (chosen.length === 0) process.exit(0);
if (!wayIn) throw new Error(`there is no way in for ${process.platform} yet`);
const program = options.app ?? buildApp();
if (readFileSync(program).includes("FAKE_STORE")) throw new Error("the way to the fake store is in the program itself; it may only come from outside");
mkdirSync(work, { recursive: true });
await wayIn.prepare(work);
await checkWayIn(program);

const all = Array.from({ length: rounds }, () => chosen).flat().map((one, number) => [one, number]);
const queue = all.filter(([{ isAlone }]) => !isAlone);
const results = [];
const since = Date.now();
for (const next of all.filter(([{ isAlone }]) => isAlone)) results.push(await play(program, ...next));
await Promise.all(Array.from({ length: AT_ONCE }, async () => {
    for (let next = queue.shift(); next; next = queue.shift()) results.push(await play(program, ...next));
}));

console.log(`\n${rounds} round${rounds === 1 ? "" : "s"} on ${process.platform}, ${Math.round((Date.now() - since) / 1000)} s`);
for (const { name } of chosen) {
    const own = results.filter((result) => result.name === name);
    const passed = own.filter(({ reason }) => !reason).length;
    console.log(`${String(passed).padStart(4)} of ${own.length}  ${name} (slowest ${Math.max(...own.map(({ seconds }) => seconds))} s)`);
}
const passed = results.filter(({ reason }) => !reason).length;
console.log(`${passed} of ${results.length} passed`);
process.exitCode = passed === results.length ? 0 : 1;
