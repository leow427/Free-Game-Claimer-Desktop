const { stringify } = JSON;

// Upstream shortens a page's text by length, which can cut a character in half, and Rust's JSON reader refuses the
// whole text over that.
export const toJson = (value: unknown): string =>
    stringify(value, (_, inner) => (typeof inner === "string" ? inner.toWellFormed() : inner));
