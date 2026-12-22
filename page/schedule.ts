// Upstream's alarms for the schedule the user chose, set from the main window without running its background.
import { background } from "@/entrypoints/background.ts";

export const initializeAlarms = (): Promise<void> => background.initializeAlarms();
