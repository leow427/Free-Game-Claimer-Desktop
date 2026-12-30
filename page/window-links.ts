// Where a link of the popup's leads: Rust opens a store's sign-in page, and Fab's free assets, in Lootnap's own window and the rest in the user's browser.
// The container's page is in that browser. It opens the tab itself, at once: a browser lets a page do that only in answer to a click.
// The window of a connected computer (docs/server.md) is a page of the container's too, and has the computer open the address.
import { call } from "./host";
import { notice } from "./window-notice";

// The addresses that lead to a store window. From Rust, like the page's first values, and again when they change; null in Lootnap's own
// window.
declare const __lootnapStoreLinks: string[] | null;
// Only the container's page has it (src/web.rs).
declare const __lootnapIsComputer: boolean | undefined;

export const isWebPage = __lootnapStoreLinks !== null;
let links = __lootnapStoreLinks;
export const storeLinks = (changed: string[]): void => void (links = changed);
export const isComputer = typeof __lootnapIsComputer !== "undefined" && __lootnapIsComputer;

/** What the connected computer does, and not its server (src/server/window.rs). */
export const own = <T>(op: string, args: Record<string, unknown>): Promise<T> => call<T>(op, args, "/own");

// `url`: a promise if it takes a moment to make, since the tab cannot wait for it.
export async function openLink(url: string | Promise<string>): Promise<void> {
    const isStoreWindow = typeof url === "string" && links?.includes(url);
    const tab = isWebPage && !isComputer && !isStoreWindow ? window.open("about:blank", "_blank") : null;
    let address: string | null = null;
    try {
        address = await call<string | null>("open", { url: await url });
    } finally {
        if (address === null) tab?.close();
    }
    if (address === null) return;
    if (isComputer) return own("open", { url: address });
    if (!tab) return notice("Your browser didn't let Lootnap open a new tab. Allow pop-ups for this page and try again.");
    tab.opener = null;
    tab.location.replace(address);
}
