// The computers that show this Lootnap and control it (docs/server.md), in the settings of the container's page. A computer that shows the
// page this way has none of it: Rust refuses it too.
import { useEffect, useState } from "react";
import { call } from "./host";
import { notice } from "./window-notice";

type Computer = { id: string; name: string; addedAt: number };
type List = { computers: Computer[]; isLinkOpen: boolean };

const LOOK_MS = 2_000;
// A computer would not find the server there.
const isOwnAddress = /^(localhost|127\.[\d.]+|\[::1\])$/.test(location.hostname);

const failed = (error: unknown): void => notice(`That didn't work: ${error instanceof Error ? error.message : error}.`);

export default function Computers() {
    const [list, setList] = useState<List | null>(null);
    const [link, setLink] = useState<string | null>(null);
    const [isCopied, setCopied] = useState(false);
    const look = async () => setList(await call<List>("computers"));

    useEffect(() => void look().catch(() => undefined), []);
    // Until a computer has used the link, or its time is over.
    useEffect(() => {
        if (!link) return;
        const timer = setInterval(() => void look().catch(() => undefined), LOOK_MS);
        return () => clearInterval(timer);
    }, [link]);
    useEffect(() => {
        if (link && list && !list.isLinkOpen) setLink(null);
    }, [list]);

    const add = async () => {
        const { word, certificate } = await call<{ word: string; certificate: string | null }>("addComputer");
        // What is known of the list is from before this link.
        await look();
        setCopied(false);
        setLink(`${location.origin}/#connect=${word}.${certificate ?? ""}`);
    };
    const remove = async ({ id }: Computer) => {
        await call("removeComputer", { id });
        await look();
    };
    const copy = async () => {
        await navigator.clipboard.writeText(link!);
        setCopied(true);
    };

    if (!list) return null;
    return (
        <div className="computers">
            <h3 className="setting-label">Computers</h3>
            <p className="hint">Lootnap on your computers can show this server and control it. A connected computer claims nothing itself.</p>
            {list.computers.length > 0 && (
                <ul>
                    {list.computers.map((computer) => (
                        <li key={computer.id}>
                            <span>
                                {computer.name}
                                <small>Added {new Date(computer.addedAt).toLocaleDateString()}</small>
                            </span>
                            <button type="button" className="btn btn-secondary" aria-label={`Remove ${computer.name}`}
                                onClick={() => void remove(computer).catch(failed)}>
                                Remove
                            </button>
                        </li>
                    ))}
                </ul>
            )}
            {link ? (
                <div className="computer-link">
                    <label>
                        In Lootnap on your computer, open Settings, choose "Use a Lootnap server" and paste this link:
                        <input type="text" readOnly value={link} onFocus={(event) => event.currentTarget.select()} />
                    </label>
                    <p className="hint">It works once and for ten minutes. Whoever has it can control this server, so don't pass it on.</p>
                    {isOwnAddress && (
                        <p className="hint hint-warn">
                            {location.hostname} means something else on every computer. Put your server's address in its place, or open this page at that address first.
                        </p>
                    )}
                    <button type="button" className="btn btn-primary" onClick={() => void copy().catch(failed)}>{isCopied ? "Copied" : "Copy link"}</button>
                </div>
            ) : location.protocol === "https:" ? (
                <button type="button" className="btn btn-secondary" onClick={() => void add().catch(failed)}>Add a computer</button>
            ) : (
                <p className="hint hint-warn">Open this page with https:// to add a computer.</p>
            )}
        </div>
    );
}
