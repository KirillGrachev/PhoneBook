import { describe, expect, it, vi } from 'vitest';
import { DirectoryVisibilityGate } from '@/api/directoryVisibility';
import type { DirectoryVisibilityDto } from '@/api/contracts';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

const visible = (epoch: string): DirectoryVisibilityDto => ({ epoch, available: true });

describe('renderer directory visibility', () => {
  it('starts closed and requires a successful probe after subscribing', async () => {
    const gate = new DirectoryVisibilityGate();
    gate.observe(visible('1'));
    expect(gate.getSnapshot().available).toBe(false);
    await gate.probe(async () => visible('1'));
    expect(gate.getSnapshot().available).toBe(true);
  });

  it('drops a delayed old initial response after a newer event', async () => {
    const gate = new DirectoryVisibilityGate();
    const response = deferred<DirectoryVisibilityDto>();
    const pending = gate.probe(() => response.promise);
    gate.observe(visible('9'));
    response.resolve(visible('8'));
    await pending;
    expect(gate.getSnapshot()).toMatchObject({ epoch: '9', available: false });
    await gate.probe(async () => visible('9'));
    expect(gate.getSnapshot().available).toBe(true);
  });

  it('orders epochs above the JavaScript safe integer range without loss', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('9007199254740992'));
    const previous = gate.getSnapshot();
    gate.observe(visible('9007199254740993'));
    gate.observe(visible('9007199254740992'));
    expect(gate.getSnapshot().epoch).toBe('9007199254740993');
    expect(gate.isCurrent(previous)).toBe(false);
  });

  it('does not rotate generation for identical verified status', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('3'));
    const previous = gate.getSnapshot();
    const listener = vi.fn();
    const stop = gate.subscribe(listener);
    await gate.probe(async () => visible('3'));
    expect(gate.isCurrent(previous)).toBe(true);
    expect(listener).not.toHaveBeenCalled();
    stop();
  });

  it('quarantines overlapping mutations, and requires a fresh probe even at the same epoch', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('4'));
    const old = gate.getSnapshot();
    const finishA = gate.beginMutation();
    const finishB = gate.beginMutation();
    await gate.probe(async () => visible('4'));
    finishA();
    await gate.probe(async () => visible('4'));
    expect(gate.getSnapshot().available).toBe(false);
    finishB();
    finishB();
    gate.observe(visible('4'));
    expect(gate.getSnapshot().available).toBe(false);
    await gate.probe(async () => visible('4'));
    expect(gate.getSnapshot().available).toBe(true);
    expect(gate.isCurrent(old)).toBe(false);
  });

  it('ignores a positive probe started before local mutation', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('2'));
    const response = deferred<DirectoryVisibilityDto>();
    const pending = gate.probe(() => response.promise);
    const finish = gate.beginMutation();
    finish();
    response.resolve(visible('2'));
    await pending;
    expect(gate.getSnapshot().available).toBe(false);
  });

  it('closes on a failed or invalid response, then recovers without reviving old snapshots', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('12'));
    const old = gate.getSnapshot();
    await gate.probe(async () => {
      throw new Error('test');
    });
    gate.observe(visible('12'));
    expect(gate.getSnapshot().available).toBe(false);
    await gate.probe(async () => visible('18446744073709551616'));
    expect(gate.getSnapshot().available).toBe(false);
    await gate.probe(async () => visible('12'));
    expect(gate.isCurrent(old)).toBe(false);
    expect(gate.getSnapshot().available).toBe(true);
  });

  it('a delayed higher epoch retires data even if another probe changed the gate', async () => {
    const gate = new DirectoryVisibilityGate();
    await gate.probe(async () => visible('2'));
    const response = deferred<DirectoryVisibilityDto>();
    const pending = gate.probe(() => response.promise);
    gate.fail();
    await gate.probe(async () => visible('2'));
    response.resolve(visible('3'));
    await pending;
    expect(gate.getSnapshot()).toMatchObject({ epoch: '3', available: false });
  });
});
