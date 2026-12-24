// Formspree, where the main window's form sends a bug report (page/window-report.tsx). It answers a page of another site as
// the real one was seen to on Dec 24 2026: whatever address the app's page has on this system, it may read the answer.

/** `store`: { isInboxFull, reports: what came in }. */
export const inbox = (store) => ({
    "formspree.io": ({ method, url, headers, body }) => {
        if (url.pathname !== "/f/mjyyanzn") return;
        const allowed = { "Access-Control-Allow-Origin": headers.origin, "Access-Control-Allow-Headers": "content-type" };
        if (method === "OPTIONS") return { headers: allowed, html: "" };
        if (store.isInboxFull) return { status: 429, headers: allowed, json: { error: "Too many" } };
        store.reports.push(JSON.parse(body));
        return { headers: allowed, json: { ok: true } };
    },
});
