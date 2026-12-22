// What upstream's background does when the user changes the schedule or "Notify about new games", done from the main
// window without running it.
import { background } from "@/entrypoints/background.ts";

export const initializeAlarms = (): Promise<void> => background.initializeAlarms();
export const handleNotifySwitch = (isOn: boolean): Promise<void> => background.handleNotifySwitch(isOn);
