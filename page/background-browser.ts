// Stands in for `wxt/browser` in background.ts: the part of the extension API it uses, each call answered by Rust.
import { call } from "./host";
import { i18n } from "./i18n";
import { keepGift } from "./kept-codes";

function createEvent() {
    type Listener = (...args: any[]) => unknown;
    // A new list each time: upstream takes a listener away while it runs.
    let listeners: Listener[] = [];
    return {
        addListener: (listener: Listener) => void (listeners = [...listeners, listener]),
        removeListener: (listener: Listener) => void (listeners = listeners.filter((other) => other !== listener)),
        emit: (...args: unknown[]) => Promise.all(listeners.map(async (listener) => listener(...args))),
    };
}

type Script = { id: string };
type Injection = { target: { tabId: number }; func?: (...args: any[]) => unknown; args?: unknown[]; files?: string[] };

export const browser = {
    action: {
        setBadgeText: ({ text }: { text: string }) => call("badge", { text }),
        // The tray's text has no colour.
        setBadgeBackgroundColor: () => undefined,
    },
    alarms: {
        create: (name: string, alarm: { when?: number; delayInMinutes?: number; periodInMinutes?: number }) => {
            const delay = alarm.delayInMinutes ?? alarm.periodInMinutes ?? 0;
            const scheduledTime = alarm.when ?? Date.now() + delay * 60_000;
            return call("alarmCreate", { alarm: { name, scheduledTime, periodInMinutes: alarm.periodInMinutes } });
        },
        get: async (name: string) => (await call("alarmGet", { name })) ?? undefined,
        clear: (name: string) => call("alarmClear", { name }),
        onAlarm: createEvent(),
    },
    // Upstream's one rule sets the Origin of its Prime Gaming request to Luna's own host. Rust has a page of that host
    // make the request (`storeFetch`), so the Origin is already that.
    declarativeNetRequest: { updateSessionRules: async () => undefined },
    i18n,
    notifications: {
        create: ({ title, message }: { title: string; message: string }) => call("notify", { title, message }),
    },
    permissions: {
        contains: ({ origins = [], permissions = [] }: { origins?: string[]; permissions?: string[] }) =>
            call("hasPermission", { origins, permissions }),
        // What Lootnap grants is fixed, so these never fire.
        onAdded: createEvent(),
        onRemoved: createEvent(),
    },
    runtime: {
        getManifest: () => ({ version: import.meta.env.UPSTREAM_VERSION }),
        // Only called to keep a browser's worker awake.
        getPlatformInfo: async () => ({}),
        getURL: (path: string) => new URL(path, location.href).href,
        // Lootnap is no extension: nothing opens when it is removed.
        setUninstallURL: async () => undefined,
        onInstalled: createEvent(),
        onStartup: createEvent(),
        onMessage: createEvent(),
    },
    scripting: {
        executeScript: async ({ target, func, args = [], files = [] }: Injection) => {
            const result = await call("execute", { tabId: target.tabId, source: func?.toString(), args, files });
            return [{ result }];
        },
        getRegisteredContentScripts: () => call("registeredScripts"),
        registerContentScripts: (scripts: Script[]) => call("registerScripts", { scripts }),
        unregisterContentScripts: ({ ids }: { ids: string[] }) => call("unregisterScripts", { ids }),
    },
    storage: { onChanged: createEvent() },
    tabs: {
        create: async ({ url }: { url: string }) => {
            await keepGift(url);
            return call("tabCreate", { url });
        },
        get: (tabId: number) => call("tabGet", { tabId }),
        query: (query: { url?: string; active?: boolean; windowId?: number }) => call("tabQuery", query),
        update: (tabId: number, { active, url }: { active?: boolean; url?: string }) => call("tabUpdate", { tabId, active, url }),
        onRemoved: createEvent(),
        remove: (tabId: number) => call("tabRemove", { tabId }),
        sendMessage: (tabId: number, message: unknown) => call("tabMessage", { tabId, message }),
    },
    windows: {
        getLastFocused: () => call("lastFocusedWindow"),
        update: (windowId: number, { drawAttention }: { drawAttention?: boolean }) => call("windowUpdate", { windowId, drawAttention }),
    },
};
