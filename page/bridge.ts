// The only way between this bundle and fgcd's Rust side (src/claim.rs). Rust evaluates `drain` and `deliver`
// on the handle installed here; the page gets no app command to call, and no `browser` or `chrome` global.
// Everything here runs in the page's own JavaScript world, so Rust treats all it reads as untrusted.
import { epicProductKey } from "@/entrypoints/utils/epicGames.ts";

// Declared by the wrapper Rust puts around this bundle: a property name and a secret, new for each run.
declare const __fgcdHandleName: string;
declare const __fgcdSecret: string;

// Taken at document start, before Epic's scripts run, so a page script swapping them later changes nothing here.
const stringify = JSON.stringify;
const parse = JSON.parse;

type Envelope = { kind: string; id?: number; [field: string]: unknown };
type ContentListener = (message: unknown, sender: object) => unknown;
type GameLink = { title: string; link: string };

const outbox: Envelope[] = [];
const answers = new Map<number, (value: unknown) => void>();
const contentListeners: ContentListener[] = [];
let lastId = 0;

// A request Rust answers by its id: extension messages and storage calls.
export function request(kind: string, fields: Record<string, unknown>): Promise<unknown> {
    const id = ++lastId;
    outbox.push({ ...fields, kind, id });
    return new Promise((resolve) => answers.set(id, resolve));
}

export function addContentListener(listener: ContentListener): void {
    contentListeners.push(listener);
}

// What Rust sends: answers to requests, the claim message background.ts sends a claim tab, and a listing request.
type Delivery = { answers?: Array<[number, unknown]>; claim?: string; list?: boolean };

export function installHandle(listGames: () => Promise<GameLink[]>): void {
    // A JSON string, so the webview hands Rust exactly what was built here.
    const drain = (secret: string): string | null => {
        if (secret !== __fgcdSecret) return null;
        return stringify({
            ready: contentListeners.length > 0,
            product: epicProductKey(location.href),
            messages: outbox.splice(0),
        });
    };
    // Returns what became of the claim message, if there was one.
    const deliver = (secret: string, json: string): string | null => {
        if (secret !== __fgcdSecret) return null;
        const delivery = parse(json) as Delivery;
        for (const [id, value] of delivery.answers ?? []) {
            answers.get(id)?.(value);
            answers.delete(id);
        }
        if (delivery.list) {
            listGames().then(
                (games) => outbox.push({ kind: "listing", games }),
                (error: unknown) => {
                    console.error("[fgcd] Listing Epic's free games failed:", error);
                    outbox.push({ kind: "listingFailed" });
                },
            );
        }
        // Only to the page Rust opened for that product: an earlier page may still answer while the next loads.
        if (delivery.claim === undefined) return "delivered";
        if (contentListeners.length === 0 || epicProductKey(location.href) !== delivery.claim) return "not ready";
        for (const listener of contentListeners) {
            try {
                listener({ target: "content", action: "claimGames" }, {});
            } catch (error: unknown) {
                console.error("[fgcd] The content script's message listener failed:", error);
            }
        }
        return "claim sent";
    };
    // Not writable, enumerable or configurable, and useless without the secret.
    Object.defineProperty(window, __fgcdHandleName, { value: Object.freeze({ drain, deliver }) });
}
