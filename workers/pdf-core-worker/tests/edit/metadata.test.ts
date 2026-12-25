import { describe, expect, it } from 'vitest';
import { PDFDocument } from 'pdf-lib';
import { editMetadata } from '../../core/edit/metadata.js';
import { makePdf } from '../fixtures.js';

describe('editMetadata', () => {
  it('leaves untouched fields alone', async () => {
    const src = await makePdf(1);
    const first = await editMetadata(src, { title: 'First' });
    const second = await editMetadata(first, { author: 'Author Only' });
    const doc = await PDFDocument.load(second);
    expect(doc.getTitle()).toBe('First');
    expect(doc.getAuthor()).toBe('Author Only');
  });
});
