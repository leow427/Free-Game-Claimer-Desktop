// Stands in for WXT's `storage` from `#imports` in the background, which may use every key.
import { call } from "./host";

const setItem = (key: string, value: unknown) => call("storageSet", { key, value: value ?? null });

export const storage = {
    getItem: (key: string) => call("storageGet", { key }),
    getItems: (keys: string[]) => Promise.all(keys.map(async (key) => ({ key, value: await call("storageGet", { key }) }))),
    setItem,
    async setItems(items: { key: string; value: unknown }[]): Promise<void> {
        for (const { key, value } of items) await setItem(key, value);
    },
};
