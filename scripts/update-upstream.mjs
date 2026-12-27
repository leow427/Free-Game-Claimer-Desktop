// Moves the submodule upstream/ to another version of the extension and checks Lootnap against it:
//   npm run update-upstream            to upstream's main
//   npm run update-upstream -- v4.3.3  to a tag, a commit or a branch
// Commits nothing.
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const upstream = path.join(root, "upstream");
// From Lootnap's folder. The program has dist/ compiled into it.
const PUT_BACK = "git submodule update upstream && npm run bundle && cargo build";

// The first that matches takes the file.
const GROUPS = [
    // Tests, other languages and what is outside the extension's source.
    ["The rest, which Lootnap does not use", /^(?!wxt-dev-wxt\/)|\.test\.|\/tests\/|\/_locales\/(?!en\/)/],
    ["Texts", /\/_locales\/en\//],
    ["The popup", /\/entrypoints\/(popup|components|hooks\/(?!useStorage\.))/],
    ["Epic", /\/entrypoints\/.*epic/i],
    ["Steam", /\/entrypoints\/.*steam/i],
    ["Other stores", /\/entrypoints\/.*(gog|indiegala|primegaming|microsoft|legacygames|redeem|redemption)/i],
    ["The background and what the stores share", /\/entrypoints\/|\/package\.json$|\/wxt\.config\.ts$/],
    ["The rest, which Lootnap does not use", /^/],
];
const UNUSED = GROUPS[0][0];

function stop(message) {
    console.error(`\n${message}`);
    process.exit(1);
}

const git = (directory, ...args) => execFileSync("git", ["-C", directory, ...args], { encoding: "utf8" }).trimEnd();

function run(step, command, args, onFailure) {
    console.log(`\n== ${step}`);
    try {
        execFileSync(command, args, { cwd: root, stdio: "inherit" });
    } catch {
        stop(`Failed: ${step}. ${onFailure}`);
    }
}

function findCommit(name) {
    // A branch is upstream's, not the submodule's own copy of it, which no fetch moves.
    for (const revision of [`refs/remotes/origin/${name}`, name]) {
        try {
            return execFileSync("git", ["-C", upstream, "rev-parse", "--verify", "--quiet", "--end-of-options", `${revision}^{commit}`], { encoding: "utf8" }).trimEnd();
        } catch {
            // Not that kind of name.
        }
    }
    return stop(`Upstream has no commit, tag or branch ${name}. The pin was not moved.`);
}

const changes = git(root, "status", "--porcelain", "--ignore-submodules=none");
if (changes) stop(`There are uncommitted changes, so nothing was done:\n${changes}\n\nIf only upstream's pin moved, this puts it back: ${PUT_BACK}`);

const notMoved = "The pin was not moved.";
// An empty upstream/ would make git act on Lootnap's own repository.
run("get the pinned version", "git", ["submodule", "update", "--init", "upstream"], notMoved);
run("fetch upstream", "git", ["-C", upstream, "fetch", "--tags", "--force", "origin"], notMoved);

const name = process.argv[2] ?? "main";
const pin = git(upstream, "rev-parse", "HEAD");
const target = findCommit(name);
const describe = (commit) => git(upstream, "log", "-1", "--format=%h (%cs, %s)", commit);
if (pin === target) {
    console.log(`\nThe pin is already at ${name}: ${describe(pin)}`);
    process.exit(0);
}

console.log(`\nFrom ${describe(pin)}\nto   ${describe(target)}`);
const listCommits = (title, range) => {
    const commits = git(upstream, "log", "--format=  %h %cs %s", range);
    if (commits) console.log(`\n${title}:\n${commits}`);
};
listCommits("New commits", `${pin}..${target}`);
listCommits("Commits the target does not have", `${target}..${pin}`);

const files = git(upstream, "diff", "--name-status", "--no-renames", pin, target).split("\n").filter(Boolean);
const grouped = new Map();
for (const file of files) {
    const [group] = GROUPS.find(([, pattern]) => pattern.test(file.split("\t")[1]));
    grouped.set(group, [...(grouped.get(group) ?? []), file]);
}
const used = GROUPS.map(([group]) => group).filter((group) => group !== UNUSED && grouped.has(group));
for (const group of [...used, UNUSED].filter((group) => grouped.has(group))) {
    console.log(`\n${group}:`);
    for (const file of grouped.get(group)) console.log(`  ${file.replace("\t", " ")}`);
}

run(`move the pin to ${target.slice(0, 7)}`, "git", ["-C", upstream, "checkout", "--quiet", "--detach", target], `Put the pin back: ${PUT_BACK}`);
const moved = `The pin is left at the new version. Fix Lootnap's side and repeat the step, or put the pin back:\n    ${PUT_BACK}`;
run("npm run bundle", process.execPath, [path.join("scripts", "bundle.mjs")], moved);
run("cargo test", "cargo", ["test"], moved);
// Without this clippy ends well in spite of its warnings.
run("cargo clippy --all-targets", "cargo", ["clippy", "--all-targets", "--", "-D", "warnings"], moved);

const steps = [];
if (used.length > 0) {
    steps.push(`Read what changed in: ${used.join("; ")}.\n    git -C upstream diff ${pin.slice(0, 7)} ${target.slice(0, 7)} -- wxt-dev-wxt`);
    steps.push("Bring every new feature and every change of the interface into Lootnap: window, menu, notifications, container (AGENTS.md, the main rule).");
    steps.push("Run cargo build, which the checks do not. Do a dry run with a test copy, then watch the first real run (docs/claiming.md).");
}
steps.push("Commit the pin, with what Lootnap's side needed for it: git add upstream && git commit");
console.log(`\nAll clean: the bundle, the tests and clippy.${used.length > 0 ? "" : " Nothing Lootnap uses has changed."} Nothing is committed. Still to do by hand:`);
steps.forEach((step, i) => console.log(`${i + 1}. ${step}`));
console.log(`To put the pin back instead: ${PUT_BACK}`);
