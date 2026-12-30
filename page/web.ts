// The container's page (docs/container.md): the main window, in the user's browser. What it has besides is in page/web-*.
import "./window";
import { follow } from "./web-live";
import { desktop, showStore, tell, type Menu, type Store } from "./web-news";
import "./web-panel";
import { storeLinks } from "./window-links";
import { forgetWrites } from "./window-storage";
import { cameBack, tellAgain } from "./window-visits";
import "./web.css";

Object.assign((globalThis as any).__lootnap, { desktop, showStore, storeLinks, menu: (news: { menu: Menu; stores: Store[] }) => tell(news) });

follow((isConnected) => {
    if (isConnected) {
        forgetWrites();
        tellAgain();
    }
    tell({ isConnected });
}, cameBack);
