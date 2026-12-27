// The base's page left a worker in browsers that keeps copies of every page. This one takes its place and goes.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(caches.delete("gui-shell-v1").then(() => self.registration.unregister())));
