import type { Readable } from 'node:stream';
import type { FileMeta } from '@pdf-everything/types';

/** Byte offsets, both inclusive, as in an HTTP Range header. */
export interface ByteRange {
  start: number;
  end: number;
}

export interface StorageService {
  put(input: {
    buffer: Buffer;
    originalName: string;
    mime: string;
  }): Promise<FileMeta>;
  get(id: string): Promise<{ meta: FileMeta; buffer: Buffer } | null>;
  /** Streams the content, or null if it is gone. The caller must consume or destroy the stream. */
  read(id: string, range?: ByteRange): Promise<Readable | null>;
  meta(id: string): Promise<FileMeta | null>;
  delete(id: string): Promise<boolean>;
  cleanupExpired(): Promise<number>;
}

export const STORAGE = Symbol('STORAGE');
