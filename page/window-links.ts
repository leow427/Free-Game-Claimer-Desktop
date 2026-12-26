// Where a link of the popup's leads: Rust opens a store's sign-in page in FGCD's own window and the rest in the user's browser.
// The container's page is in that browser. It opens the tab itself, at once: a browser lets a page do that only in answer to a click.
import { call } from "./host";

// The addresses that lead to a sign-in window. From Rust, like the page's first values; null in FGCD's own window.
declare const __fgcdSignIns: string[] | null;

export const isWebPage = __fgcdSignIns !== null;

export async function openLink(url: string): Promise<void> {
    const tab = __fgcdSignIns?.includes(url) === false ? window.open("about:blank", "_blank") : null;
    let address: string | null = null;
    try {
        address = await call<string | null>("open", { url });
    } finally {
        if (address === null) tab?.close();
    }
    if (!tab || address === null) return;
    tab.opener = null;
    tab.location.replace(address);
}
