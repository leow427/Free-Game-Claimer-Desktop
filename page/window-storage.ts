// Stands in for WXT's `storage` from `#imports` in the main window. Rust puts every value in the page before it loads,
// so the first paint waits for no read, and reports what other processes change.
import { call } from "./host";

export { browser } from "./window-browser";

type Watcher = (value: any) => void;

declare const __fgcdStorage: Record<string, unknown>;
const values = new Map(Object.entries(__fgcdStorage));
const watchers = new Map<string, Set<Watcher>>();

function show(key: string, value: unknown): void {
    if (JSON.stringify(value) === JSON.stringify(values.get(key) ?? null)) return;
    values.set(key, value);
    for (const watcher of [...(watchers.get(key) ?? [])]) watcher(value);
}

// Called by Rust.
export function storageChanged(changes: Record<string, unknown>): void {
    for (const [key, value] of Object.entries(changes)) show(key, value);
}

const getItem = async (key: string): Promise<any> => values.get(key) ?? null;

async function setItem(key: string, value: unknown): Promise<void> {
    show(key, value ?? null);
    await call("storageSet", { key, value: value ?? null });
    // Upstream's background watches this switch. In a claim run it is there and does it.
    if (key === "local:notifyNewGames" && values.get("local:isClaiming") !== true) {
        const schedule = "/schedule.js";
        await (await import(schedule)).handleNotifySwitch(value === true);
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
