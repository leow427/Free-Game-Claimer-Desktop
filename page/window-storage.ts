// Stands in for WXT's `storage` from `#imports` in the main window. Rust puts every value in the page before it loads,
// so the first paint waits for no read, and reports what other processes change.
import { Platforms } from "@/entrypoints/enums/platforms.ts";
import { CLAIMED_VISIBLE_PLATFORMS_KEY, VISIBLE_PLATFORMS_KEY, withStoreShown } from "@/entrypoints/utils/platformFilter.ts";
import { PLATFORM_BY_FLAG_KEY } from "@/entrypoints/utils/platformToggles.ts";
import { call } from "./host";
import { setWarningsAside, showRunResult } from "./window-browser";
import { withOwnClaims } from "./window-own-claims";

export { browser } from "./window-browser";

type Watcher = (value: any) => void;

declare const __lootnapStorage: Record<string, unknown>;
// Tells this page's writes from those of the same page in another browser. Empty in Lootnap's own window.
declare const __lootnapPage: string;
const values = new Map(Object.entries(__lootnapStorage));
const watchers = new Map<string, Set<Watcher>>();

function show(key: string, value: unknown): void {
    if (JSON.stringify(value) === JSON.stringify(values.get(key) ?? null)) return;
    values.set(key, value);
    for (const watcher of [...(watchers.get(key) ?? [])]) watcher(withOwnClaims(key, value));
}

// The number of the last write to each key.
const writes = new Map<string, number>();
let writeCount = 0;

// The container's page has a new connection, and Rust counts from none again.
export const forgetWrites = (): void => writes.clear();

// Called by Rust, also after each write, with what is stored. `lastWrite`: the last of the page's writes it had done by then.
// What it says of a key with a later one is outdated.
export function storageChanged(changes: Record<string, unknown>, lastWrite = Infinity): void {
    for (const [key, value] of Object.entries(changes)) {
        if ((writes.get(key) ?? 0) <= lastWrite) show(key, value);
    }
}

const getItem = async (key: string): Promise<any> => withOwnClaims(key, values.get(key) ?? null);

async function setItem(key: string, value: unknown): Promise<void> {
    show(key, value ?? null);
    writes.set(key, ++writeCount);
    await call("storageSet", { key, value: value ?? null, page: __lootnapPage, n: writeCount });
    // Upstream's background watches these switches. In a claim run it is there and does it.
    if (key === "local:notifyNewGames" && !(await call("isChecking"))) {
        const schedule = "/schedule.js";
        await (await import(schedule)).handleNotifySwitch(value === true);
    }
    const store = PLATFORM_BY_FLAG_KEY[key.replace("local:", "") as keyof typeof PLATFORM_BY_FLAG_KEY];
    if (store && value === false && !(await call("isChecking"))) {
        await setWarningsAside(store, "storeOff");
        // It goes off with Epic.
        if (store === Platforms.Epic) await setWarningsAside(Platforms.Fab, "storeOff");
        await showRunResult();
    }
    // A choice of stores from before Fab would hide its games.
    if (store === Platforms.Fab && value === true) {
        for (const list of [VISIBLE_PLATFORMS_KEY, CLAIMED_VISIBLE_PLATFORMS_KEY]) {
            const stored = values.get(`local:${list}`);
            const shown = withStoreShown(stored, Platforms.Fab);
            if (shown && shown !== stored) await setItem(`local:${list}`, shown);
        }
    }
}

export const storage = {
    getItem,
    getItems: (keys: string[]) => Promise.all(keys.map(async (key) => ({ key, value: await getItem(key) }))),
    setItem,
    async setItems(items: { key: string; value: unknown }[]): Promise<void> {
        for (const { key, value } of items) await setItem(key, value);
    },
    watch(key: string, watcher: Watcher): () => void {
        const known = watchers.get(key) ?? new Set();
        watchers.set(key, known.add(watcher));
        return () => void known.delete(watcher);
    },
};
