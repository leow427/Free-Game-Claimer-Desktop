// In place of upstream's ListOnlySwitch in the main window: FGCD's Start at login, then that switch.
import { useLayoutEffect, useState } from "react";
import ListOnlySwitch from "@/entrypoints/components/ListOnlySwitch.tsx";
import { call } from "./host";
import { storage, storageChanged } from "./window-storage";

// The tray's word for it (src/window.rs). It is in no storage: the system has it.
const KEY = "fgcd:startsAtLogin";

export default function StartAtLogin() {
    const [isOn, setIsOn] = useState(false);
    // Before the first paint, or the switch would slide from off to on at every opening.
    useLayoutEffect(() => {
        void storage.getItem(KEY).then((on) => setIsOn(on === true));
        return storage.watch(KEY, (on) => setIsOn(on === true));
    }, []);
    const change = (on: boolean) => {
        // Shown at once. The tray then says what is so, which is a change back when it could not be done.
        storageChanged({ [KEY]: on });
        void call("startAtLogin", { on });
    };
    return (
        <>
            <div className="switch-row">
                <label className="setting-label">
                    <input type="checkbox" role="switch" className="switch" checked={isOn} onChange={(event) => change(event.currentTarget.checked)} />
                    Start at login
                </label>
            </div>
            <ListOnlySwitch />
        </>
    );
}
