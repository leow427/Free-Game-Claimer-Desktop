// The proxy the test build sends every address to. It answers for the stores it plays and refuses every other host, so
// nothing a test does reaches the internet.

import http from "node:http";
import https from "node:https";

export async function startServer(certificate, sites) {
    const requests = [];
    const refused = new Set();
    const errors = [];
    const sockets = new Set();
    let isGone = false;
    const answerTo = async (request, response) => {
        const url = new URL(request.url, `https://${request.headers.host}`);
        const chunks = [];
        for await (const chunk of request) chunks.push(chunk);
        requests.push({ at: Date.now(), method: request.method, host: url.host, path: url.pathname });
        // FGCD opens it to ask the store something from there.
        if (url.pathname === "/robots.txt") return response.writeHead(200, { "Content-Type": "text/plain" }).end("User-agent: *\n");
        const asked = { method: request.method, url, headers: request.headers, body: Buffer.concat(chunks).toString() };
        const answer = await Promise.resolve(asked).then(sites[url.host]).catch((error) => {
            errors.push(`${url.host}${url.pathname}: ${error.message}`);
            return { status: 500, html: "The fake store has a bug" };
        });
        if (response.destroyed) return;
        const { status = 200, headers = {}, html, json } = answer ?? { status: 404, html: "Not found" };
        const type = json === undefined ? "text/html; charset=utf-8" : "application/json";
        response.writeHead(status, { "Content-Type": type, "Cache-Control": "no-store", ...headers });
        response.end(request.method === "HEAD" ? undefined : json === undefined ? html : JSON.stringify(json));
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
