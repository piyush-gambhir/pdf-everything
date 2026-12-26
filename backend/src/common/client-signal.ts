import { AsyncLocalStorage } from 'node:async_hooks';
import { Module, type MiddlewareConsumer, type NestModule } from '@nestjs/common';
import type { NextFunction, Request, Response } from 'express';

/** The client disconnected before its reply was sent. Nobody is left to answer. */
export class ClientGoneError extends Error {
  constructor() {
    super('The client disconnected before the reply was sent.');
    this.name = 'ClientGoneError';
  }
}

const clients = new AsyncLocalStorage<AbortSignal>();

/**
 * A signal for one worker call: it aborts after `timeoutMs`, or with a
 * {@link ClientGoneError} once the client of the current request disconnects.
 */
export function workerSignal(timeoutMs: number): AbortSignal {
  const timeout = AbortSignal.timeout(timeoutMs);
  const client = clients.getStore();
  return client ? AbortSignal.any([timeout, client]) : timeout;
}

/**
 * `close` on the response also follows every completed reply, hence the
 * `writableFinished` check; `close` on the request only means its body was read.
 */
export function trackClient(_req: Request, res: Response, next: NextFunction): void {
  const client = new AbortController();
  res.once('close', () => {
    if (!res.writableFinished) client.abort(new ClientGoneError());
  });
  clients.run(client.signal, next);
}

@Module({})
export class ClientSignalModule implements NestModule {
  configure(consumer: MiddlewareConsumer): void {
    consumer.apply(trackClient).forRoutes('{*path}');
  }
}
