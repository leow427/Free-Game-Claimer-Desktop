// What a computer had claimed itself before it was connected to a server (docs/server.md). Its window counts and lists that with what the
// server claims: nobody has fewer games for having connected. Only shown so. What the server goes by when it claims stays its own.
import { addClaimRecord, type ClaimRecord, readClaimHistory } from "@/entrypoints/utils/claimHistory.ts";
import { readCounter } from "@/entrypoints/utils/helpers.ts";

// Only a connected computer has it (src/server/window.rs).
declare const __lootnapClaimed: { counter: unknown; history: unknown } | undefined;
const own = typeof __lootnapClaimed === "undefined" ? null : __lootnapClaimed;

const at = ({ claimedAt }: ClaimRecord): number => Date.parse(claimedAt);

/** The value of that key as the window shows it. `value`: the server's. */
export function withOwnClaims(key: string, value: unknown): unknown {
    if (own && key === "local:counter") return readCounter(value) + readCounter(own.counter);
    if (own && key === "local:claimHistory") {
        // The server also lists what it finds in a store's library, and so what this computer claimed. Upstream's list takes each game once.
        const both = [...readClaimHistory(value), ...readClaimHistory(own.history)].sort((one, other) => at(one) - at(other));
        return both.reduce<ClaimRecord[]>(addClaimRecord, []);
    }
    return value;
}
