import { createHash, randomUUID } from 'node:crypto';
import { mkdirSync } from 'node:fs';
import {
  mkdir,
  open,
  readdir,
  readFile,
  rename,
  rm,
  stat,
  unlink,
  writeFile,
} from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import type { Readable } from 'node:stream';
import { setImmediate as yieldToEventLoop } from 'node:timers/promises';
import Database from 'better-sqlite3';
import { Logger, type OnModuleInit, type OnModuleDestroy } from '@nestjs/common';
import type { FileMeta } from '@pdf-everything/types';
import type { ByteRange, StorageService } from './storage.service.js';

// Larger than the 64 KB default: fewer reads and writes per download, at most a few chunks in memory.
const READ_CHUNK_BYTES = 512 * 1024;
const HASH_SLICE_BYTES = 256 * 1024;
// Far longer than any upload takes to store.
const STALE_TEMP_MS = 3600_000;

interface FileRow {
  id: string;
  sha256: string;
  size: number;
  mime: string;
  original_name: string;
  created_at: string;
  expires_at: string;
  path: string;
}

export class LocalFsStorage implements StorageService, OnModuleInit, OnModuleDestroy {
  private readonly db: Database.Database;
  private readonly logger = new Logger(LocalFsStorage.name);
  private cleanupTimer?: ReturnType<typeof setInterval>;
  private cleanupTask?: Promise<void>;
  private mutation: Promise<unknown> = Promise.resolve();
  private readonly uploads = new Set<Promise<unknown>>();
  private readonly tempDir: string;

  constructor(
    private readonly rootDir: string,
    private readonly ttlHours: number,
  ) {
    if (!Number.isFinite(ttlHours) || ttlHours <= 0) {
      throw new Error('FILE_TTL_HOURS must be a positive number');
    }
    this.rootDir = resolve(rootDir);
    this.tempDir = join(this.rootDir, '.tmp');
    const dbPath = join(this.rootDir, '.metadata.sqlite');
    mkdirSync(this.tempDir, { recursive: true });
    this.db = new Database(dbPath);
    this.db.pragma('journal_mode = WAL');
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS files (
        id TEXT PRIMARY KEY,
        sha256 TEXT NOT NULL,
        size INTEGER NOT NULL,
        mime TEXT NOT NULL,
        original_name TEXT NOT NULL,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        path TEXT NOT NULL
      );
      CREATE INDEX IF NOT EXISTS idx_files_sha ON files(sha256);
      CREATE INDEX IF NOT EXISTS idx_files_expires ON files(expires_at);
      CREATE TABLE IF NOT EXISTS pending_unlinks (sha256 TEXT PRIMARY KEY, path TEXT NOT NULL);
      CREATE TRIGGER IF NOT EXISTS enqueue_orphan AFTER DELETE ON files
      WHEN NOT EXISTS (SELECT 1 FROM files WHERE sha256 = OLD.sha256)
      BEGIN
        INSERT OR IGNORE INTO pending_unlinks VALUES (OLD.sha256, OLD.path);
      END;
      CREATE TRIGGER IF NOT EXISTS cancel_unlink AFTER INSERT ON files
      BEGIN
        DELETE FROM pending_unlinks WHERE sha256 = NEW.sha256;
      END;
    `);
  }

  async onModuleInit(): Promise<void> {
    await this.cleanupExpired();
    this.cleanupTimer = setInterval(() => {
      if (this.cleanupTask) return;
      this.cleanupTask = this.cleanupExpired()
        .then(() => undefined)
        .catch((error: unknown) => this.logger.error('File cleanup failed', error))
        .finally(() => {
          this.cleanupTask = undefined;
        });
    }, 60_000);
    this.cleanupTimer.unref();
  }

  async onModuleDestroy(): Promise<void> {
    clearInterval(this.cleanupTimer);
    await this.cleanupTask;
    await Promise.allSettled(this.uploads);
    await this.mutation;
    this.db.close();
  }

  async put(input: { buffer: Buffer; originalName: string; mime: string }): Promise<FileMeta> {
    const tempPath = join(this.tempDir, randomUUID());
    const upload = this.store(input, tempPath);
    this.uploads.add(upload);
    try {
      return await upload;
    } catch (error) {
      await rm(tempPath, { force: true }).catch(() => undefined);
      throw error;
    } finally {
      this.uploads.delete(upload);
    }
  }

  /** Hashes and writes before queueing, so the queue only waits for a rename and an insert. */
  private async store(
    input: { buffer: Buffer; originalName: string; mime: string },
    tempPath: string,
  ): Promise<FileMeta> {
    const sha256 = await hashWithoutBlocking(input.buffer);
    const relPath = join(sha256.slice(0, 2), sha256);
    const absPath = join(this.rootDir, relPath);
    const writeTemp = () => writeFile(tempPath, input.buffer, { flag: 'wx' });

    let reuse = await hasSize(absPath, input.buffer.byteLength);
    if (!reuse) await writeTemp();

    return this.mutate(async () => {
      if (reuse && !(await hasSize(absPath, input.buffer.byteLength))) {
        // A delete removed the existing bytes while this upload was queued.
        reuse = false;
        await writeTemp();
      }
      if (!reuse) await moveIntoPlace(tempPath, absPath);

      const id = randomUUID();
      const now = new Date();
      const expires = new Date(now.getTime() + this.ttlHours * 3600_000);
      this.db
        .prepare(
          `INSERT INTO files (id, sha256, size, mime, original_name, created_at, expires_at, path)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
        )
        .run(
          id,
          sha256,
          input.buffer.byteLength,
          input.mime,
          input.originalName,
          now.toISOString(),
          expires.toISOString(),
          relPath,
        );

      return {
        id,
        sha256,
        size: input.buffer.byteLength,
        mime: input.mime,
        originalName: input.originalName,
        createdAt: now.toISOString(),
        expiresAt: expires.toISOString(),
      };
    });
  }

  async meta(id: string): Promise<FileMeta | null> {
    const row = this.activeRow(id);
    return row ? rowToMeta(row) : null;
  }

  async get(id: string): Promise<{ meta: FileMeta; buffer: Buffer } | null> {
    const row = this.activeRow(id);
    if (!row) return null;
    try {
      const buffer = await readFile(join(this.rootDir, row.path));
      return { meta: rowToMeta(row), buffer };
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      throw error;
    }
  }

  async delete(id: string): Promise<boolean> {
    return this.mutate(async () => {
      const deleted = this.db
        .prepare<[string], { sha256: string }>('DELETE FROM files WHERE id = ? RETURNING sha256')
        .get(id);
      if (!deleted) return false;
      const pending = this.db
        .prepare<[string], { path: string }>('SELECT path FROM pending_unlinks WHERE sha256 = ?')
        .get(deleted.sha256);
      if (pending) await this.unlinkOrphan(deleted.sha256, pending.path);
      return true;
    });
  }

  // The delete trigger journals the last reference in the same transaction as
  // the metadata deletion. A restart or temporary filesystem error is retryable.
  private async unlinkOrphan(sha256: string, path: string): Promise<void> {
    try {
      await unlink(join(this.rootDir, path));
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') {
        this.logger.warn(`File removal failed, will retry: ${String(error)}`);
        return;
      }
    }
    this.db.prepare('DELETE FROM pending_unlinks WHERE sha256 = ?').run(sha256);
  }

  /**
   * Removes what a crash left behind. Only by age: during a rolling restart another process can
   * still be writing here.
   */
  private async removeStaleTempFiles(): Promise<void> {
    const oldest = Date.now() - STALE_TEMP_MS;
    for (const name of await readdir(this.tempDir)) {
      const path = join(this.tempDir, name);
      const stats = await stat(path).catch(() => null);
      if (stats && stats.mtimeMs < oldest) await rm(path, { force: true }).catch(() => undefined);
    }
  }

  async cleanupExpired(): Promise<number> {
    await this.removeStaleTempFiles().catch((error: unknown) =>
      this.logger.warn(`Temporary files were not cleaned up: ${String(error)}`),
    );
    return this.mutate(async () => {
      const now = new Date().toISOString();
      const result = this.db.prepare('DELETE FROM files WHERE expires_at <= ?').run(now);
      const pending = this.db
        .prepare<[], Pick<FileRow, 'sha256' | 'path'>>('SELECT sha256, path FROM pending_unlinks')
        .all();
      for (const row of pending) await this.unlinkOrphan(row.sha256, row.path);
      return result.changes;
    });
  }

  private mutate<T>(action: () => Promise<T>): Promise<T> {
    const result = this.mutation.then(action);
    this.mutation = result.catch(() => undefined);
    return result;
  }

  async read(id: string, range?: ByteRange): Promise<Readable | null> {
    const row = this.activeRow(id);
    if (!row) return null;
    // Opened before returning, so a missing file is known before any response header is sent, and a
    // delete during the download cannot cut it short.
    const file = await open(join(this.rootDir, row.path)).catch((error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT') return null;
      throw error;
    });
    if (!file) return null;
    try {
      const { size } = await file.stat();
      if (size !== row.size) {
        throw new Error(`Stored file ${id} has ${size} bytes, expected ${row.size}`);
      }
      return file.createReadStream({ ...range, highWaterMark: READ_CHUNK_BYTES });
    } catch (error) {
      await file.close();
      throw error;
    }
  }

  private activeRow(id: string): FileRow | undefined {
    return this.db
      .prepare<[string, string], FileRow>('SELECT * FROM files WHERE id = ? AND expires_at > ?')
      .get(id, new Date().toISOString());
  }
}

async function hashWithoutBlocking(buffer: Buffer): Promise<string> {
  const hash = createHash('sha256');
  for (let offset = 0; offset < buffer.byteLength; offset += HASH_SLICE_BYTES) {
    if (offset > 0) await yieldToEventLoop();
    hash.update(buffer.subarray(offset, offset + HASH_SLICE_BYTES));
  }
  return hash.digest('hex');
}

/** Creates the target directory only when it is missing, which saves a disk call per upload. */
async function moveIntoPlace(from: string, to: string): Promise<void> {
  try {
    await rename(from, to);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    await mkdir(dirname(to), { recursive: true });
    await rename(from, to);
  }
}

/** The size check also rejects a file cut short by a crash. */
async function hasSize(path: string, size: number): Promise<boolean> {
  return stat(path).then(
    (stats) => stats.size === size,
    () => false,
  );
}

function rowToMeta(row: FileRow): FileMeta {
  return {
    id: row.id,
    sha256: row.sha256,
    size: row.size,
    mime: row.mime,
    originalName: row.original_name,
    createdAt: row.created_at,
    expiresAt: row.expires_at,
  };
}
