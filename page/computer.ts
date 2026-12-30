// The main window of a computer that is connected to a server (docs/server.md), beside the script that every main window has (page/window.ts):
// how it hears from that server. Of the stores' windows there it tells this computer's Rust, which shows them (src/server/window.rs).
import { call } from "./host";
import { AWAY, follow } from "./web-live";

const lootnap = (globalThis as any).__lootnap;

lootnap.desktop = (news: object) => void call("desktop", { ...news }, "/own").catch(() => undefined);
lootnap.showStore = () => void call("showStore", {}, "/own").catch(() => undefined);

follow((isConnected) => {
    if (isConnected) {
        lootnap.forgetWrites();
        lootnap.tellAgain();
    }
    lootnap.stay(isConnected ? "" : AWAY);
}, lootnap.cameBack);
