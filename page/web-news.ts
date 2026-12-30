// What Rust last told the container's page (`show_menu` and `show_desktop` in src/window.rs), for its parts to show.
import { useEffect, useState } from "react";

export type Menu = {
    status: string[];
    last_check: string;
    next_check: string;
    is_unreadable: boolean;
    is_damaged: boolean;
    needs_user: boolean;
    is_busy: boolean;
    is_claiming: boolean;
    has_claim: boolean;
    waiting: [title: string, page: string][];
    open_claim: string | null;
    needs_link: boolean;
    codes: unknown[];
    automatic: boolean;
};
export type Store = { id: string; name: string; signedIn: boolean | null; isOn: boolean; isSigningIn: boolean; isChecking: boolean; isUnknown: boolean; needsEpic: boolean };
export type StoreWindow = { id: string; title: string; needs_user: boolean };

const news = {
    isConnected: true,
    menu: null as Menu | null,
    stores: [] as Store[],
    /** The one in front comes last. */
    windows: [] as StoreWindow[],
    /** A sign-in or a store was asked for, and its window has not come yet. */
    isOpening: false,
    /** The user has put the panel away: the id of the window in it, or "" for one that has not come yet. */
    hidden: null as string | null,
    /** The user wants to see a window that does not need them. */
    isWatching: false,
};
export type News = typeof news;

const readers = new Set<(news: News) => void>();

export function tell(change: Partial<News>): void {
    Object.assign(news, change);
    readers.forEach((read) => read({ ...news }));
}

export function useNews(): News {
    const [shown, show] = useState({ ...news });
    useEffect(() => {
        readers.add(show);
        show({ ...news });
        return () => void readers.delete(show);
    }, []);
    return shown;
}

const needsUser = ({ needs_user }: StoreWindow) => needs_user;

let wasOpening = false;

export function desktop({ windows, isOpening }: { windows: StoreWindow[]; isOpening: boolean }): void {
    // Its process may end a moment after the window: that is no window to wait for.
    const isAwaited = isOpening && windows.length === 0 && (news.isOpening || !wasOpening);
    // The same window may need the user again later.
    const isHidden = news.hidden === "" ? isAwaited && news.isOpening : windows.some((window) => needsUser(window) && window.id === news.hidden);
    wasOpening = isOpening;
    tell({ windows, isOpening: isAwaited, hidden: isHidden ? news.hidden : null, isWatching: news.isWatching && windows.length > 0 });
}

/** The window the panel is to show: one that needs the user, else one they want to see. Null: no panel. */
export function shownWindow({ windows, isOpening, hidden, isWatching }: News): { window?: StoreWindow } | null {
    const window = windows.findLast(needsUser) ?? (isWatching ? windows.at(-1) : undefined);
    const isWanted = window !== undefined || isOpening;
    return isWanted && hidden !== (window?.id ?? "") ? { window } : null;
}

export const hide = (window: StoreWindow | undefined): void => tell({ hidden: window?.id ?? "", isWatching: false });
/** Only one that needs the user, if they have put it away. */
export const showStore = (): void => tell({ hidden: null });
export const show = (): void => tell({ hidden: null, isWatching: !news.windows.some(needsUser) });
