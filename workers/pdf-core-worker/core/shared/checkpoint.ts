import { setImmediate } from 'node:timers/promises';

/**
 * Stops abandoned work: throws once `signal` has aborted. It first gives the
 * event loop a turn, because a disconnect is only seen there and awaiting an
 * already settled promise does not get that far.
 */
export async function checkpoint(signal: AbortSignal | undefined): Promise<void> {
  if (!signal) return;
  await setImmediate();
  signal.throwIfAborted();
}
