// Idempotent catalog and simulation requests may contend for two local workers.
export async function historyRequest(options: RequestInit) {
  for (const delay of [0, 350, 700, 1200]) {
    if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
    options.signal?.throwIfAborted();
    const response = await fetch("/api/history", options);
    if (response.status !== 429) return response;
    await response.body?.cancel();
  }
  throw Error("Research workers busy. Retry shortly.");
}
