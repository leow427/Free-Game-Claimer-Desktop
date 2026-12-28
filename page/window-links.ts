// Where a link of the popup's leads: Rust opens a store's sign-in page, and Fab's free assets, in Lootnap's own window and the rest in the user's browser.
// The container's page is in that browser. It opens the tab itself, at once: a browser lets a page do that only in answer to a click.
import { call } from "./host";
import { notice } from "./window-notice";

// The addresses that lead to a store window. From Rust, like the page's first values; null in Lootnap's own window.
declare const __lootnapStoreLinks: string[] | null;

export const isWebPage = __lootnapStoreLinks !== null;

// `url`: a promise if it takes a moment to make, since the tab cannot wait for it.
export async function openLink(url: string | Promise<string>): Promise<void> {
    const isStoreWindow = typeof url === "string" && __lootnapStoreLinks?.includes(url);
    const tab = isWebPage && !isStoreWindow ? window.open("about:blank", "_blank") : null;
    let address: string | null = null;
    try {
        address = await call<string | null>("open", { url: await url });
    } finally {
        if (address === null) tab?.close();
    }
    if (address === null) return;
    if (!tab) return notice("Your browser didn't let Lootnap open a new tab. Allow pop-ups for this page and try again.");
    tab.opener = null;
    tab.location.replace(address);
}
