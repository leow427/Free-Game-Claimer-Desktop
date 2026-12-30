// A store's window of a server's, on a computer that is connected to it (docs/server.md). It listens by itself: the main window, which it
// covers, does not. Whether it stays open is for this computer's Rust to say (src/server/window.rs).
import { createRoot } from "react-dom/client";
import { call } from "./host";
import { AWAY, follow } from "./web-live";
import { tell, useNews, type StoreWindow } from "./web-news";
import { StoreView } from "./web-store";
import { notice, stay } from "./window-notice";

function desktop(news: { windows: StoreWindow[] }): void {
    tell({ windows: news.windows });
    void call("desktop", { ...news }, "/own").catch(() => undefined);
}

function Store() {
    const { windows } = useNews();
    return (
        <main className="web-store">
            <StoreView isOpen window={windows.findLast(({ needs_user }) => needs_user)}/>
        </main>
    );
}

Object.assign(globalThis, { __lootnap: { desktop, notice } });
createRoot(document.getElementById("root")!).render(<Store/>);
// Not the id that Rust gave it, so that this window counts as no opening of Lootnap, at which every store is asked (`Openings`, src/window.rs).
(globalThis as any).__lootnapPage = `store-${(globalThis as any).__lootnapPage}`;
follow((isConnected) => stay(isConnected ? "" : AWAY));
