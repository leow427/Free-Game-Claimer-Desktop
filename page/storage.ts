// Stands in for WXT's `storage` from `#imports`: only getItem and setItem, which is all the Epic content
// script's imports call. Rust keeps the values in one file and decides which keys a page may read or write.
import { request } from "./bridge";

export const storage = {
    getItem: (key: string): Promise<unknown> => request("storageGet", { key }),
    async setItem(key: string, value: unknown): Promise<void> {
        await request("storageSet", { key, value });
    },
};
