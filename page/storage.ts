// Stands in for WXT's `storage` from `#imports` in the content scripts. Rust keeps the values in one file and decides
// which keys a store's page may read or write.
import { request } from "./handle";

const getItem = (key: string): Promise<unknown> => request("storageGet", { key });

export const storage = {
    getItem,
    getItems: (keys: string[]) => Promise.all(keys.map(async (key) => ({ key, value: await getItem(key) }))),
    async setItem(key: string, value: unknown): Promise<void> {
        await request("storageSet", { key, value: value ?? null });
    },
};
