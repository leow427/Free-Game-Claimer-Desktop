// The last group of the settings (docs/server.md): in Lootnap's own window "Use a Lootnap server", with which this computer shows that server
// and claims nothing itself, and from then on which one it is. On the server's page the computers that do so.
import { useRef, useState } from "react";
import { call } from "./host";
import Computers from "./web-computers";
import { isComputer, isWebPage, own } from "./window-links";
import { notice } from "./window-notice";

// Only a connected computer has them (src/server/window.rs).
declare const __lootnapServer: string;
declare const __lootnapIsWide: boolean;

// For upstream's settings (scripts/bundle.mjs).
export const ServerSettings = () => (isComputer ? <Connected /> : isWebPage ? <Computers /> : <UseServer />);

function Connected() {
    const [isWide, setWide] = useState(__lootnapIsWide);
    const change = async (on: boolean) => {
        setWide(on);
        try {
            // This window then loads the other page (src/window.rs).
            await own("wideLayout", { on });
        } catch (error) {
            setWide(!on);
            notice(`The layout is as it was: ${(error as Error).message}.`);
        }
    };
    const disconnect = async () => {
        try {
            // This window then shows this computer's own page again.
            await own("disconnect", {});
        } catch (error) {
            notice(`This computer is still connected: ${(error as Error).message}.`);
        }
    };
    return (
        <>
            <div className="server-row">
                <p className="hint">Your server {__lootnapServer} does the claiming, and this window shows and controls it.</p>
                <button type="button" className="btn btn-disconnect" onClick={() => void disconnect()}>Disconnect</button>
            </div>
            <div className="switch-row">
                <label className="setting-label">
                    <input type="checkbox" role="switch" className="switch" checked={isWide} onChange={(event) => void change(event.currentTarget.checked)} />
                    Wide layout
                </label>
                <p className="hint switch-hint">Shows your server as a browser does, with the stores beside everything else.</p>
            </div>
        </>
    );
}

function UseServer() {
    const dialog = useRef<HTMLDialogElement>(null);
    const [link, setLink] = useState("");
    const [status, setStatus] = useState("");
    const [isBusy, setBusy] = useState(false);

    const connect = async () => {
        setBusy(true);
        setStatus("Connecting…");
        try {
            // This window then shows that one (src/window.rs).
            setStatus(`Connected to ${await call<string>("connectServer", { link })}.`);
        } catch (error) {
            setStatus(`${error instanceof Error ? error.message : error}.`);
            setBusy(false);
        }
    };

    return (
        <div className="switch-row">
            <button type="button" className="link-button" aria-haspopup="dialog" onClick={() => dialog.current!.showModal()}>Use a Lootnap server</button>
            <p className="hint">For a Lootnap that runs in Docker. It does the claiming, and this computer shows and controls it.</p>
            {/* What was begun cannot be taken back, so it stays until then. Escape closes it even where a page objects. */}
            <dialog ref={dialog} className="health-dialog report-dialog" aria-labelledby="server-title" aria-describedby="server-means"
                onClose={() => isBusy && dialog.current!.showModal()}>
                <form className="health-dialog__body" onSubmit={(event) => {
                    event.preventDefault();
                    void connect();
                }}>
                    <h2 id="server-title" className="health-dialog__title">Use a Lootnap server</h2>
                    <p id="server-means" className="health-dialog__help">
                        This computer then claims nothing itself, not even while the server is away. You can disconnect it again here in the settings.
                    </p>
                    <fieldset disabled={isBusy}>
                        <label>
                            Link from the server's page
                            <textarea rows={4} required spellcheck={false} value={link} onInput={(event) => setLink(event.currentTarget.value)}
                                aria-describedby="server-link" />
                        </label>
                        <p id="server-link" className="hint">Open your server's page in a browser. There, choose Settings and "Add a computer".</p>
                    </fieldset>
                    <p className="report-status" role="status">{status}</p>
                    <div className="health-dialog__actions">
                        <button type="button" className="btn btn-secondary" disabled={isBusy} onClick={() => dialog.current!.close()}>Cancel</button>
                        <button type="submit" className="btn btn-primary" disabled={isBusy || link.trim() === ""}>Connect</button>
                    </div>
                </form>
            </dialog>
        </div>
    );
}
