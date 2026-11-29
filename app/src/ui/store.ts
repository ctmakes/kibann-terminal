// What the page remembers between runs (localStorage). Storage can be
// unavailable (a private window, a full disk): then nothing is remembered
// and nothing fails.

/** The value kept under `key`, or null. */
export function load(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Keep `value` under `key`; false when it couldn't be kept. */
export function save(key: string, value: string): boolean {
  try {
    localStorage.setItem(key, value);
    return true;
  } catch {
    return false;
  }
}
