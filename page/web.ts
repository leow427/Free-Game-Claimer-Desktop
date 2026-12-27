// The container's page (docs/container.md): the main window, in the user's browser. What it has besides is in page/web-*.
import "./window";
import { desktop, tell, type Menu, type Store } from "./web-news";
import { hello } from "./web-live";
import "./web-panel";
import "./web.css";

Object.assign((globalThis as any).__lootnap, { hello, desktop, menu: (news: { menu: Menu; stores: Store[] }) => tell(news) });
