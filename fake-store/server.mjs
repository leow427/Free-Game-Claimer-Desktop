// The proxy the test build sends every address to. It answers for the stores it plays and refuses every other host, so
// nothing a test does reaches the internet.

import http from "node:http";
import https from "node:https";

/** Runs in every page: a request without an answer, which the webview gives up when the page goes. A hidden page's timers are too slow. */
function stayInTouch() {
    if (window !== top) return;
    const start = () => fetch(`/still-open?${encodeURIComponent(location.pathname)}`).catch(() => {});
    // Before that it could keep the page from having loaded, and some pages never load.
    window.addEventListener("load", () => setTimeout(start));
}

const IN_TOUCH = `<script>(${stayInTouch})()</script>`;

export async function startServer(certificate, sites) {
    const requests = [];
    const pages = [];
    const refused = new Set();
    const errors = [];
    const sockets = new Set();
    let isGone = false;
    const answerTo = async (request, response) => {
        const url = new URL(request.url, `https://${request.headers.host}`);
        if (url.pathname === "/still-open") {
            const page = { host: url.host, path: decodeURIComponent(url.search.slice(1)), from: Date.now(), until: null };
            pages.push(page);
            return void response.on("close", () => { page.until = Date.now(); });
        }
        const chunks = [];
        for await (const chunk of request) chunks.push(chunk);
        requests.push({ at: Date.now(), method: request.method, host: url.host, path: url.pathname });
        // Lootnap opens it to ask the store something from there. IndieGala answers it with a page of its own.
        if (url.pathname === "/robots.txt") {
            const [type, text] = url.host.endsWith(".indiegala.com") ? ["text/html", `<h1>Not found</h1>${IN_TOUCH}`] : ["text/plain", "User-agent: *\n"];
            return response.writeHead(200, { "Content-Type": type }).end(text);
        }
        const asked = { method: request.method, url, headers: request.headers, body: Buffer.concat(chunks).toString() };
        const answer = await Promise.resolve(asked).then(sites[url.host]).catch((error) => {
            errors.push(`${url.host}${url.pathname}: ${error.message}`);
            return { status: 500, html: "The fake store has a bug" };
        });
        if (response.destroyed) return;
        const { status = 200, headers = {}, html, json } = answer ?? { status: 404, html: "Not found" };
        const type = json === undefined ? "text/html; charset=utf-8" : "application/json";
        response.writeHead(status, { "Content-Type": type, "Cache-Control": "no-store", ...headers });
        const text = typeof html === "string" ? html.replace("</body>", () => `${IN_TOUCH}</body>`) : html;
        response.end(request.method === "HEAD" ? undefined : json === undefined ? text : JSON.stringify(json));
    };
    const stores = https.createServer(certificate, (request, response) => {
        answerTo(request, response).catch((error) => {
            // The app was killed or the store stopped half way through it.
            if (!request.destroyed) errors.push(`${request.url}: ${error.message}`);
        });
    });
    // Closed while idle, a connection could take the page's next POST with it, which no browser sends again.
    stores.keepAliveTimeout = 0;
    const proxy = http.createServer((_, response) => response.writeHead(403).end());
    proxy.on("connection", (socket) => {
        sockets.add(socket);
        socket.on("close", () => sockets.delete(socket)).on("error", () => {});
        if (isGone) socket.destroy();
    });
    proxy.on("connect", (request, socket, head) => {
        const host = request.url.replace(/:443$/, "");
        if (!Object.hasOwn(sites, host)) {
            refused.add(host);
            return socket.end("HTTP/1.1 403 Forbidden\r\n\r\n");
        }
        socket.write("HTTP/1.1 200 Connection established\r\n\r\n");
        if (head.length > 0) socket.unshift(head);
        stores.emit("connection", socket);
    });
    await new Promise((resolve, reject) => proxy.once("error", reject).listen(0, "127.0.0.1", resolve));
    const cut = () => sockets.forEach((socket) => socket.destroy());
    return {
        port: proxy.address().port,
        requests,
        /** The pages that have loaded: { host, path, from, until }, the last null while it is open. */
        pages,
        refused,
        errors,
        /** Cuts every connection until `comeBack`. It keeps its port, which would soon be another case's. */
        leave() {
            isGone = true;
            cut();
        },
        comeBack() {
            isGone = false;
        },
        stop() {
            proxy.close();
            cut();
        },
    };
}
