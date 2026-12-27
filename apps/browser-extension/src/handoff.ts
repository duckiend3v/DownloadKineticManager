import type { Item, Proof } from './policy.ts';

export const host = 'app.dkm.desktop';
/** The browser identity DKM needs for signed or logged-in downloads
 * (ADR-027). The cookie is never stored by the extension. */
export type Auth = { cookie?: string; referer?: string; userAgent?: string };
export type Offer = { url: string; proof?: Proof; browserId?: number; auth?: Auth };
export type Ticket = {
  id: string;
  key: string;
  browserId?: number;
  stage: 'intent' | 'commit';
  time: number;
  reservation: string;
};
export type Result = 'sent' | 'browser' | 'pending' | 'duplicate' | 'filtered' | 'busy' | 'started';
type IO = {
  request: (message: object, signal: AbortSignal) => Promise<unknown>;
  current: () => Promise<boolean>;
  cancel: (id: number) => Promise<void>;
  lookup: (id: number) => Promise<Item | undefined>;
  save: (ticket: Ticket) => Promise<void>;
  finish: (ticket: Ticket, sent: boolean) => Promise<void>;
};

function exact(value: unknown, id: string, status: string, size: number) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const msg = value as Record<string, unknown>;
  if (msg.v !== 1 || msg.id !== id || msg.status !== status || Object.keys(msg).length !== size)
    return null;
  return msg;
}
export function reply(value: unknown, id: string, status: string) {
  return exact(value, id, status, 3) !== null;
}
function reservation(value: unknown, id: string) {
  const msg = exact(value, id, 'ready', 4);
  return typeof msg?.reservation === 'string' &&
    /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(msg.reservation)
    ? msg.reservation
    : null;
}
async function response(send: IO['request'], message: object, ms: number): Promise<unknown> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const controller = new AbortController();
  try {
    return await Promise.race([
      send(message, controller.signal),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), ms);
      }),
    ]);
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
    controller.abort();
  }
}
export async function ask(
  send: IO['request'],
  id: string,
  op: string,
  status: string,
  extra: object = {},
  ms = 8000,
) {
  return reply(await response(send, { ...extra, v: 1, id, op }, ms), id, status);
}

export async function connectedToDesktop(send: IO['request']) {
  if (await ask(send, crypto.randomUUID(), 'ping', 'online', {}, 5500)) return true;
  // A cold desktop can outlive the first native port. Retry only the health check.
  await new Promise((resolve) => setTimeout(resolve, 150));
  return ask(send, crypto.randomUUID(), 'ping', 'online', {}, 2300);
}
async function release(t: Ticket, io: Pick<IO, 'request'>) {
  await ask(io.request, t.id, 'release', 'accepted', { reservation: t.reservation }, 1500);
}
async function reconcileIntent(t: Ticket, io: Pick<IO, 'lookup' | 'save' | 'finish' | 'request'>) {
  let after: Item | undefined;
  try {
    after = await io.lookup(t.browserId!);
  } catch {
    return 'pending' as const;
  }
  if (!after || after.state === 'in_progress') return 'pending' as const;
  if (after.state !== 'interrupted' || after.error !== 'USER_CANCELED') {
    try {
      await release(t, io);
      await io.finish(t, false);
    } catch {
      return 'pending' as const;
    }
    return 'browser' as const;
  }
  const committedIntent = { ...t, stage: 'commit' as const };
  try {
    await io.save(committedIntent);
  } catch {
    return 'pending' as const;
  }
  return committedIntent;
}

export async function settle(
  ticket: Ticket,
  io: Pick<IO, 'request' | 'lookup' | 'save' | 'finish'>,
): Promise<Result> {
  let t = ticket;
  try {
    if (t.stage === 'intent') {
      const reconciled = await reconcileIntent(t, io);
      if (typeof reconciled === 'string') return reconciled;
      t = reconciled;
    }
    const accepted = await ask(io.request, t.id, 'commit', 'accepted', {
      reservation: t.reservation,
    });
    if (!accepted) return 'pending';
    await io.finish(t, true);
    return 'sent';
  } catch {
    return 'pending';
  }
}

export async function transfer(offer: Offer, key: string, io: IO): Promise<Result> {
  const id = crypto.randomUUID();
  const existing = offer.browserId !== undefined;
  if (offer.url.includes('#')) return 'browser';
  if (existing && !offer.proof) return 'browser';
  const p = offer.proof;
  const data = {
    url: offer.url,
    ...(p && p.size > 0 ? { expectedBytes: p.size } : {}),
    ...(p?.tag && p.size > 0 ? { etag: p.tag } : {}),
    ...offer.auth,
  };
  try {
    if (!(await io.current())) return 'browser';
  } catch {
    return 'browser';
  }
  const prepared = reservation(
    await response(io.request, { ...data, v: 1, id, op: 'prepare' }, 8000),
    id,
  );
  if (!prepared) return 'browser';

  let ticket: Ticket = {
    id,
    key,
    browserId: offer.browserId,
    time: Date.now(),
    reservation: prepared,
    stage: existing ? 'intent' : 'commit',
  };
  if (!existing && !(await io.current().catch(() => false))) {
    await release(ticket, io);
    return 'browser';
  }
  try {
    await io.save(ticket);
  } catch {
    await release(ticket, io);
    return 'browser';
  }
  // No cancellation has been attempted yet. Never leave a commit ticket
  // eligible for retry if the final browser check failed.
  if (existing && !(await io.current().catch(() => false))) {
    await release(ticket, io);
    await io.finish(ticket, false);
    return 'browser';
  }
  if (existing) {
    try {
      await io.cancel(offer.browserId!);
    } catch {
      // Cancellation can race completion; only the download record can resolve the race.
    }
    const reconciled = await reconcileIntent(ticket, io);
    if (typeof reconciled === 'string') return reconciled;
    ticket = reconciled;
  }
  return settle(ticket, io);
}
