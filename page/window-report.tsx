// The form for a bug report. It stands in for upstream's utils/problemReport.ts in the main window, so upstream's own ways
// to report open it too. Rust makes the report (src/report.rs); what the form shows is what it sends.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { healthLabel } from "@/entrypoints/utils/popupText.ts";
import { collectDiagnostics, type ReportContext } from "@/entrypoints/utils/problemReport.ts";
import { call } from "./host";
import { openLink } from "./window-links";

// The one outside address the page may connect to (POLICY in src/window.rs). Not a secret: a website's contact form shows its own.
const INBOX = "https://formspree.io/f/mjyyanzn";
const SEND_LIMIT_MS = 20_000;

const EMPTY = { happened: "", steps: "", contact: "", about: null as string | null, hasDiagnostics: true, includesLog: false };
type Draft = typeof EMPTY;
type Report = { fields: { _subject: string; message: string; email?: string }; issue: string };
type Status = keyof typeof NOTICES;

const NOTICES = {
    idle: "",
    sending: "Sending…",
    sent: "Sent. Thank you for the report.",
    failed: "Couldn't send the report. Try again later, or report it on GitHub.",
};

async function make({ hasDiagnostics, ...draft }: Draft): Promise<Report> {
    const diagnostics = hasDiagnostics ? await collectDiagnostics().catch(() => "unavailable") : null;
    return call("report", { draft: { ...draft, diagnostics } });
}

function goesTo({ contact, hasDiagnostics, includesLog }: Draft): string {
    const hasContact = contact.trim() !== "";
    const parts = [
        "your words",
        ...(hasContact ? ["your email address"] : []),
        "Lootnap's version",
        "your system",
        ...(hasDiagnostics ? ["diagnostics"] : []),
        ...(includesLog ? ["Lootnap's log"] : []),
    ];
    const list = `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
    return `Goes to Lootnap's developer: ${list}.${hasContact ? "" : " It's anonymous unless you add your email."}`;
}

const preview = ({ fields }: Report) =>
    ["To: Lootnap's developer, through Formspree", ...(fields.email ? [`Reply to: ${fields.email}`] : []), `Subject: ${fields._subject}`, "", fields.message].join("\n");

let open: (about: string | null) => void;

// Upstream's name for it. `context`: the store's warning it was opened from.
export function openProblemReport(context?: ReportContext): void {
    open(context ? `${context.platform}: ${healthLabel(context.problem)}` : null);
}

function ReportForm() {
    const dialog = useRef<HTMLDialogElement>(null);
    const actions = useRef<HTMLDivElement>(null);
    const sending = useRef<AbortController | null>(null);
    const [draft, setDraft] = useState(EMPTY);
    const [status, setStatus] = useState<Status>("idle");
    const [isPreviewOpen, setIsPreviewOpen] = useState(false);
    const [report, setReport] = useState<Report | null>(null);
    const isBlank = draft.happened.trim() === "";
    const isDone = status === "sending" || status === "sent";
    const change = (changes: Partial<Draft>) => setDraft((draft) => ({ ...draft, ...changes }));

    useLayoutEffect(() => {
        open = (about) => {
            if (dialog.current!.open && status !== "sent") return;
            const kept = status === "sent" ? EMPTY : draft;
            // A draft kept from a warning is still about that one.
            const isStarted = `${kept.happened}${kept.steps}`.trim() !== "";
            setDraft({ ...kept, about: about ?? (isStarted ? kept.about : null) });
            setStatus("idle");
            if (!dialog.current!.open) dialog.current!.showModal();
        };
    });

    useEffect(() => {
        if (!isPreviewOpen || isDone) return;
        let isCurrent = true;
        make(draft).then((made) => isCurrent && setReport(made), () => isCurrent && setReport(null));
        return () => void (isCurrent = false);
    }, [draft, isPreviewOpen, isDone]);

    // What a failure adds may be below the edge of a small window.
    useEffect(() => {
        if (status === "failed") actions.current!.scrollIntoView({ block: "nearest" });
    }, [status]);

    const send = async () => {
        const request = new AbortController();
        sending.current = request;
        setStatus("sending");
        const timer = setTimeout(() => request.abort(), SEND_LIMIT_MS);
        let isSent = false;
        try {
            const made = await make(draft);
            setReport(made);
            const response = await fetch(INBOX, {
                method: "POST",
                headers: { "Content-Type": "application/json", Accept: "application/json" },
                body: JSON.stringify(made.fields),
                credentials: "omit",
                referrerPolicy: "no-referrer",
                signal: request.signal,
            });
            isSent = response.ok;
        } catch {
            // The user hears of it below. Its words go nowhere else.
        }
        clearTimeout(timer);
        // Closed meanwhile.
        if (sending.current !== request) return;
        sending.current = null;
        setStatus(isSent ? "sent" : "failed");
    };

    // Also for Esc. The draft stays for the next time.
    const closed = () => {
        sending.current?.abort();
        sending.current = null;
        setStatus((status) => (status === "sent" ? status : "idle"));
    };

    const reportOnGitHub = () => openLink(make(draft).then(({ issue }) => issue));

    return (
        <dialog ref={dialog} className="health-dialog report-dialog" aria-labelledby="report-title" aria-describedby="report-goes-to" onClose={closed}>
            <div className="health-dialog__body">
                <h2 id="report-title" className="health-dialog__title">Report a bug</h2>
                <p id="report-goes-to" className="health-dialog__help">{goesTo(draft)}</p>
                {draft.about && <p className="health-dialog__detail">About {draft.about}</p>}
                <fieldset disabled={isDone}>
                    <label>
                        What happened?
                        <textarea rows={4} required value={draft.happened} onInput={(event) => change({ happened: event.currentTarget.value })} />
                    </label>
                    <label>
                        Steps to reproduce (optional)
                        <textarea rows={2} value={draft.steps} onInput={(event) => change({ steps: event.currentTarget.value })} />
                    </label>
                    <label>
                        Your email, if you'd like a reply (optional)
                        <input type="email" value={draft.contact} onInput={(event) => change({ contact: event.currentTarget.value })} />
                    </label>
                    <Switch label="Include diagnostics" isOn={draft.hasDiagnostics} onChange={(hasDiagnostics) => change({ hasDiagnostics })}
                        hint="Each store's state, the schedule, recent activity and game titles." />
                    <Switch label="Include Lootnap's log" isOn={draft.includesLog} onChange={(includesLog) => change({ includesLog })}
                        hint="What Lootnap did and when: checks, claims, games, the store windows you opened and Epic's game pages you visited in them. No passwords, cookies or account names." />
                </fieldset>
                <details onToggle={(event) => setIsPreviewOpen(event.currentTarget.open)}>
                    <summary>What will be sent</summary>
                    <pre tabIndex={0}>{report ? preview(report) : ""}</pre>
                </details>
                <p className="report-status" role="status">{NOTICES[status]}</p>
                {status === "failed" && (
                    <p className="health-dialog__detail">
                        GitHub needs an account, and anyone can read a report there. Your email address and Lootnap's log stay out of it.
                    </p>
                )}
                <div ref={actions} className="health-dialog__actions">
                    {status === "failed" && (
                        <button type="button" className="btn btn-secondary" onClick={() => void reportOnGitHub()}>Report on GitHub instead</button>
                    )}
                    <button type="button" className="btn btn-secondary" onClick={() => dialog.current!.close()}>
                        {status === "sent" ? "Close" : "Cancel"}
                    </button>
                    <button type="button" className="btn btn-primary" disabled={isBlank || isDone} onClick={() => void send()}>Send report</button>
                </div>
            </div>
        </dialog>
    );
}

function Switch({ label, hint, isOn, onChange }: { label: string; hint: string; isOn: boolean; onChange: (isOn: boolean) => void }) {
    const id = `report-${label.replace(/\W+/g, "-")}`;
    return (
        <div className="switch-row">
            <label className="setting-label">
                <input type="checkbox" role="switch" className="switch" checked={isOn} aria-describedby={id}
                    onChange={(event) => onChange(event.currentTarget.checked)} />
                {label}
            </label>
            <p id={id} className="hint switch-hint">{hint}</p>
        </div>
    );
}

// For upstream's header, beside Donate (scripts/bundle.mjs).
export function ReportButton() {
    return (
        <button type="button" className="report-button" title="Report a bug" aria-label="Report a bug" aria-haspopup="dialog" onClick={() => openProblemReport()}>
            <svg width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M5 7.5a3 3 0 0 1 6 0v3a3 3 0 0 1-6 0ZM8 7.5v6M6.2 4.8 5 2.5M9.8 4.8 11 2.5M5 9H1.8M14.2 9H11M5 6.8 2.6 5.2M11 6.8l2.4-1.6M5.2 11.5l-2.4 1.8M10.8 11.5l2.4 1.8" />
            </svg>
            <span>Report a bug</span>
        </button>
    );
}

const place = document.createElement("div");
document.body.append(place);
createRoot(place).render(<ReportForm />);
