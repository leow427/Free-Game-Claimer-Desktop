// hooks/useStorage.ts imports React for its hooks; the Epic content script only calls getStorageItem from that
// file, so the bundle drops these. They throw if that ever changes.
function unavailable(): never {
    throw new Error("React is not part of lootnap's page bundle");
}

export const useCallback = unavailable;
export const useEffect = unavailable;
export const useRef = unavailable;
export const useState = unavailable;
