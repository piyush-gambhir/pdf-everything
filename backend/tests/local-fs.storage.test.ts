import {
  mkdir,
  mkdtemp,
  access,
  readdir,
  rm,
  stat,
  truncate,
  utimes,
  writeFile,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LocalFsStorage } from '../src/files/storage/local-fs.storage.js';

describe('local file retention', () => {
  let root: string;
  let storage: LocalFsStorage;
  const input = {
    buffer: Buffer.from('shared PDF bytes'),
    originalName: 'input.pdf',
    mime: 'application/pdf',
  };

  beforeEach(async () => {
    root = await mkdtemp(join(tmpdir(), 'pdf-everything-storage-'));
    storage = new LocalFsStorage(root, 1);
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
    vi.setSystemTime(new Date('2026-09-05T12:00:00Z'));
  });

  afterEach(async () => {
    await storage?.onModuleDestroy();
    vi.useRealTimers();
    if (root) await rm(root, { recursive: true, force: true });
  });

  it('stops serving content and metadata exactly at expiry, before the next cleanup', async () => {
    const file = await storage.put(input);
    expect((await storage.get(file.id))?.buffer).toEqual(input.buffer);
    vi.setSystemTime(new Date(file.expiresAt));
    expect(await storage.get(file.id)).toBeNull();
    expect(await storage.meta(file.id)).toBeNull();
  });

  it('keeps shared bytes until the final file reference expires', async () => {
    const first = await storage.put(input);
    vi.setSystemTime(new Date('2026-09-05T12:30:00Z'));
    const second = await storage.put(input);
    vi.setSystemTime(new Date(first.expiresAt));
    expect(await storage.cleanupExpired()).toBe(1);
    expect((await storage.get(second.id))?.buffer).toEqual(input.buffer);
    vi.setSystemTime(new Date(second.expiresAt));
    expect(await storage.cleanupExpired()).toBe(1);
    await expect(access(join(root, first.sha256.slice(0, 2), first.sha256))).rejects.toMatchObject({
      code: 'ENOENT',
    });
  });

  it('removes expired files during startup and periodic maintenance', async () => {
    const first = await storage.put(input);
    vi.setSystemTime(new Date(first.expiresAt));
    await storage.onModuleInit();
    expect(await storage.delete(first.id)).toBe(false);
    const second = await storage.put(input);
    vi.setSystemTime(new Date(second.expiresAt));
    await vi.advanceTimersByTimeAsync(60_000);
    await storage.onModuleDestroy();
    storage = new LocalFsStorage(root, 1);
    expect(await storage.delete(second.id)).toBe(false);
  });

  const contentPath = (sha256: string) => join(root, sha256.slice(0, 2), sha256);
  const tempFiles = () => readdir(join(root, '.tmp'));

  it.each(['delete', 'expiry'])(
    'retries failed %s after restart, unless bytes are shared again',
    async (mode) => {
      const first = await storage.put(input);
      const other = await storage.put({ ...input, buffer: Buffer.from('other') });
      for (const file of [first, other]) {
        const path = contentPath(file.sha256);
        await rm(path);
        await mkdir(path);
      }
      if (mode === 'delete') {
        await storage.delete(first.id);
        await storage.delete(other.id);
      } else {
        vi.setSystemTime(new Date(first.expiresAt));
        expect(await storage.cleanupExpired()).toBe(2);
      }
      expect(await storage.meta(first.id)).toBeNull();
      await storage.onModuleDestroy();
      for (const file of [first, other]) {
        const path = contentPath(file.sha256);
        await rm(path, { recursive: true });
        await writeFile(path, input.buffer);
      }
      storage = new LocalFsStorage(root, 1);
      const replacement = await storage.put(input);
      expect(await storage.cleanupExpired()).toBe(0);
      expect((await storage.get(replacement.id))?.buffer).toEqual(input.buffer);
      await expect(access(contentPath(other.sha256))).rejects.toMatchObject({ code: 'ENOENT' });
    },
  );

  it('finishes small uploads and deletes while a large upload is still being stored', async () => {
    let largeDone = false;
    const large = storage.put({ ...input, buffer: Buffer.alloc(32 * 1024 * 1024) }).then((file) => {
      largeDone = true;
      return file;
    });
    const small = await storage.put(input);
    expect(await storage.delete(small.id)).toBe(true);
    expect(largeDone).toBe(false);
    expect((await storage.get((await large).id))?.buffer.byteLength).toBe(32 * 1024 * 1024);
  });

  it('stores concurrent uploads of the same bytes once', async () => {
    const files = await Promise.all(Array.from({ length: 5 }, () => storage.put(input)));
    expect(new Set(files.map((file) => file.id)).size).toBe(5);
    for (const file of files) {
      expect((await storage.get(file.id))?.buffer).toEqual(input.buffer);
    }
    expect(await readdir(join(root, files[0]!.sha256.slice(0, 2)))).toEqual([files[0]!.sha256]);
    expect(await tempFiles()).toEqual([]);
  });

  it('does not rewrite bytes that are already stored', async () => {
    const first = await storage.put(input);
    const before = await stat(contentPath(first.sha256));
    await storage.put(input);
    expect((await stat(contentPath(first.sha256))).ino).toBe(before.ino);
  });

  it('writes the bytes again when a queued delete removes them after they were found', async () => {
    const first = await storage.put(input);
    const others = await Promise.all(
      Array.from({ length: 200 }, (_, i) => storage.put({ ...input, buffer: Buffer.from(`${i}`) })),
    );
    const deletes = [...others, first].map((file) => storage.delete(file.id));
    const again = await storage.put(input);
    await Promise.all(deletes);
    expect((await storage.get(again.id))?.buffer).toEqual(input.buffer);
  });

  it('replaces a stored file that a crash cut short', async () => {
    const first = await storage.put(input);
    await truncate(contentPath(first.sha256), 3);
    const second = await storage.put(input);
    expect((await storage.get(second.id))?.buffer).toEqual(input.buffer);
  });

  it('removes the temporary file when an upload cannot be stored', async () => {
    const { sha256 } = await storage.put(input);
    await rm(join(root, sha256.slice(0, 2)), { recursive: true });
    await writeFile(join(root, sha256.slice(0, 2)), 'not a directory');
    await expect(storage.put(input)).rejects.toThrow();
    expect(await tempFiles()).toEqual([]);
  });

  it('removes temporary files left by a crash, but not those another process is writing', async () => {
    await storage.onModuleDestroy();
    const leftover = join(root, '.tmp', 'leftover');
    await writeFile(leftover, 'partial');
    const old = new Date(Date.now() - 2 * 3600_000);
    await utimes(leftover, old, old);
    await writeFile(join(root, '.tmp', 'in-progress'), 'partial');
    storage = new LocalFsStorage(root, 1);
    await storage.onModuleInit();
    expect(await tempFiles()).toEqual(['in-progress']);
  });

  it('waits for an upload that is still hashing before closing', async () => {
    const upload = storage.put({ ...input, buffer: Buffer.alloc(4 * 1024 * 1024) });
    await storage.onModuleDestroy();
    const file = await upload;
    storage = new LocalFsStorage(root, 1);
    expect((await storage.get(file.id))?.buffer.byteLength).toBe(4 * 1024 * 1024);
  });

  it('preserves a concurrent upload when deleting the last reference to the same bytes', async () => {
    const first = await storage.put(input);
    const [, replacement] = await Promise.all([storage.delete(first.id), storage.put(input)]);
    expect((await storage.get(replacement.id))?.buffer).toEqual(input.buffer);
  });

  it('batches expired cleanup across multiple shared references without removing active bytes', async () => {
    const first = await storage.put(input);
    const second = await storage.put(input);
    const other = await storage.put({
      ...input,
      buffer: Buffer.from('distinct PDF bytes'),
    });
    vi.setSystemTime(new Date('2026-09-05T12:30:00Z'));
    const active = await storage.put(input);

    vi.setSystemTime(new Date(first.expiresAt));
    expect(await storage.cleanupExpired()).toBe(3);
    expect((await storage.get(active.id))?.buffer).toEqual(input.buffer);
    await expect(access(join(root, other.sha256.slice(0, 2), other.sha256))).rejects.toMatchObject({
      code: 'ENOENT',
    });
    await expect(
      access(join(root, first.sha256.slice(0, 2), first.sha256)),
    ).resolves.toBeUndefined();
    expect(await storage.cleanupExpired()).toBe(0);
  });

  it('returns null when the backing file is missing on disk', async () => {
    const file = await storage.put(input);
    await rm(join(root, file.sha256.slice(0, 2), file.sha256));
    expect(await storage.get(file.id)).toBeNull();
  });
});
