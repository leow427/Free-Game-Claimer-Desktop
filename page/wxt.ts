// Stands in for WXT's defineContentScript, defineUnlistedScript and defineBackground, which upstream's files import or use as globals:
// the definition is used as it is.
export const defineContentScript = <T>(definition: T): T => definition;
export const defineBackground = <T>(definition: T): T => definition;
export const defineUnlistedScript = (main: () => unknown): { main: () => unknown } => ({ main });
