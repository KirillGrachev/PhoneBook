import { useSyncExternalStore } from 'react';
import { listen } from '@tauri-apps/api/event';

import { invokeCommand, isTauri } from './backend';
import type { DirectoryVisibilityDto } from './contracts';

export interface VisibilitySnapshot {
  epoch: string | null;
  available: boolean;
  generation: number;
}

const DEMO: VisibilitySnapshot = { epoch: null, available: true, generation: 0 };
const INITIAL: VisibilitySnapshot = { epoch: null, available: false, generation: 0 };

function validEpoch(epoch: unknown): epoch is string {
  return typeof epoch === 'string' && /^(0|[1-9][0-9]{0,19})$/.test(epoch) && BigInt(epoch) <= 18446744073709551615n;
}

/** One renderer trust boundary; generations also invalidate same-epoch failures and mutations. */
export class DirectoryVisibilityGate {
  private snapshot = INITIAL;
  private listeners = new Set<() => void>();
  private mutations = 0;
  private observation = 0;
  private requiresProbe = true;

  getSnapshot = (): VisibilitySnapshot => this.snapshot;
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  private publish(epoch: string | null, available: boolean, force = false): void {
    if (!force && epoch === this.snapshot.epoch && available === this.snapshot.available) return;
    this.snapshot = { epoch, available, generation: this.snapshot.generation + 1 };
    for (const listener of this.listeners) listener();
  }

  observe(value: DirectoryVisibilityDto, fromProbe = false): void {
    if (!validEpoch(value?.epoch) || typeof value.available !== 'boolean') {
      this.fail();
      return;
    }
    const current = this.snapshot.epoch;
    if (current !== null && BigInt(value.epoch) < BigInt(current)) return;
    if (fromProbe && this.mutations === 0) this.requiresProbe = false;
    const available = this.mutations === 0 && value.available && !this.requiresProbe;
    if (current !== value.epoch || available !== this.snapshot.available) this.observation++;
    this.publish(value.epoch, available);
  }

  fail(): void {
    this.observation++;
    this.requiresProbe = true;
    this.publish(this.snapshot.epoch, false);
  }

  async probe(fetch: () => Promise<DirectoryVisibilityDto>): Promise<void> {
    const observation = this.observation;
    try {
      const result = await fetch();
      // A newer event or mutation supersedes this IPC response, including failure.
      if (observation === this.observation) {
        this.observe(result, true);
      } else if (
        validEpoch(result?.epoch) &&
        this.snapshot.epoch !== null &&
        BigInt(result.epoch) > BigInt(this.snapshot.epoch)
      ) {
        // A higher epoch can retire data but an obsolete probe cannot reopen it.
        this.requiresProbe = true;
        this.observe(result);
      }
    } catch {
      if (observation === this.observation) this.fail();
    }
  }

  beginMutation(): () => void {
    this.mutations++;
    this.requiresProbe = true;
    this.observation++;
    this.publish(this.snapshot.epoch, false, true);
    let ended = false;
    return () => {
      if (ended) return;
      ended = true;
      this.mutations--;
      this.requiresProbe = true;
      this.observation++;
      // A fresh probe is required even if the native epoch did not change.
      this.publish(this.snapshot.epoch, false, true);
    };
  }

  isCurrent(snapshot: VisibilitySnapshot): boolean {
    return (
      snapshot.available &&
      this.snapshot.available &&
      snapshot.generation === this.snapshot.generation &&
      snapshot.epoch === this.snapshot.epoch
    );
  }
}

export const directoryVisibility = new DirectoryVisibilityGate();
let monitoring = false;
let listenerReady = false;

async function requestVisibility(): Promise<DirectoryVisibilityDto> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      invokeCommand<DirectoryVisibilityDto>('get_directory_visibility'),
      new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new Error('Directory verification timed out')), 5000);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

export function getDirectorySnapshot(): VisibilitySnapshot {
  return isTauri() ? directoryVisibility.getSnapshot() : DEMO;
}

export function currentDirectorySnapshot(snapshot: VisibilitySnapshot): boolean {
  return !isTauri() || directoryVisibility.isCurrent(snapshot);
}

export function useDirectoryVisibility(testMode = false): VisibilitySnapshot {
  const snapshot = useSyncExternalStore(directoryVisibility.subscribe, getDirectorySnapshot, getDirectorySnapshot);
  return testMode ? DEMO : snapshot;
}

/** Subscribe before probing; on subscription failure remain closed and retry. */
export function startDirectoryVisibilityMonitor(): () => void {
  if (!isTauri() || monitoring) return () => {};
  monitoring = true;
  let disposed = false;
  let unlisten: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const cycle = async () => {
    if (disposed) return;
    try {
      if (!unlisten) {
        const handle = await listen<DirectoryVisibilityDto>('directory-visibility', ({ payload }) => {
          if (!disposed) directoryVisibility.observe(payload);
        });
        if (disposed) {
          handle();
          return;
        }
        unlisten = handle;
        listenerReady = true;
      }
      await directoryVisibility.probe(requestVisibility);
    } catch {
      if (!disposed) directoryVisibility.fail();
    }
    if (!disposed)
      timer = setTimeout(() => {
        void cycle();
      }, 5000);
  };
  void cycle();
  return () => {
    disposed = true;
    monitoring = false;
    listenerReady = false;
    clearTimeout(timer);
    unlisten?.();
    directoryVisibility.fail();
  };
}

export function beginDirectoryMutation(): () => void {
  if (!isTauri()) return () => {};
  const end = directoryVisibility.beginMutation();
  return () => {
    end();
    if (listenerReady) void directoryVisibility.probe(requestVisibility);
  };
}

export async function directoryMutation<T>(operation: () => Promise<T>): Promise<T> {
  if (!isTauri()) return operation();
  const end = beginDirectoryMutation();
  try {
    return await operation();
  } finally {
    end();
  }
}

/** Reject results from a retired renderer generation, including requests that cannot be canceled. */
export async function guardDirectoryResult<T>(
  operation: () => Promise<T>,
  snapshot = getDirectorySnapshot(),
): Promise<T> {
  if (!currentDirectorySnapshot(snapshot)) throw new Error('Directory visibility changed');
  const value = await operation();
  if (isTauri() && listenerReady) await directoryVisibility.probe(requestVisibility);
  if (!currentDirectorySnapshot(snapshot)) throw new Error('Directory visibility changed');
  return value;
}
