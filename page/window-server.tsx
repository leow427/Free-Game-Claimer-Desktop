// The last group of the settings (docs/server.md): in Lootnap's own window "Use a Lootnap server", with which this computer shows that server
// and claims nothing itself. On the server's page the computers that do so.
import { useRef, useState } from "react";
import { call } from "./host";
import Computers from "./web-computers";
import { isComputer, isWebPage } from "./window-links";

// For upstream's settings (scripts/bundle.mjs).
export const ServerSettings = () => (isWebPage ? isComputer ? null : <Computers /> : <UseServer />);

function UseServer() {
    const dialog = useRef<HTMLDialogElement>(null);
    const [link, setLink] = useState("");
    const [status, setStatus] = useState("");
    const [isBusy, setBusy] = useState(false);

    const connect = async () => {
        setBusy(true);
        setStatus("Connecting…");
        try {
            const name = await call<string>("connectServer", { link });
            // Lootnap's icon now closes this window and opens the server's page.
            setStatus(`Connected to ${name}. Its page opens in a moment.`);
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
                        This computer then claims nothing itself, not even while the server is away. You can disconnect it again in the menu of Lootnap's icon.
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
