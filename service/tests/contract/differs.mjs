const NOT_REDACTION =
  'This is not redaction: a drawing or font that a removed page shares with a kept page stays in the file as a whole. Do not use it to protect information in such drawings.';
/** What the document now says about the operations with these summaries. */
const WARNINGS = {
  'Crop pages by trimming margins (in PDF points, 1pt = 1/72 inch)':
    'Cropping hides, it does not remove: what is cut off stays in the file, and any editor can show it again.',
  'Extract specified pages into a new PDF': NOT_REDACTION,
  'Remove specified pages from a PDF': NOT_REDACTION,
  'Split a PDF into multiple PDFs (returns FileMeta[] since output is multi-file)':
    'This is not redaction: a drawing or font that pages of several parts share is in each of them as a whole.',
};
/** Adds them to a text of JSON, spaced as it is. */
const warned = (text) =>
  text.replace(/("summary": ?)"([^"]*)",(\s*)/g, (all, key, summary, space) =>
    summary in WARNINGS
      ? `${all}${key.replace('summary', 'description')}"${WARNINGS[summary]}",${space}`
      : all,
  );

/** What is different from v0.2.0 on purpose: the answer to expect, from the one it gave. */
export function differs(name, answer) {
  const { headers, body } = answer;
  const other = () => {
    if (headers.etag) headers.etag = undefined;
    if (headers['content-length']) headers['content-length'] = undefined;
  };

  // Health says how the workers are locked up, in a header.
  if (name.startsWith('health'))
    headers['x-pdf-sandbox'] = process.env.PDF_DOCKER_ARGS?.includes('SANDBOX=limits')
      ? 'limits'
      : 'locked';

  // Says which engine made a PDF.
  if (answer.status === 200 && /^(html|markdown)/.test(name)) headers['x-pdf-renderer'] = 'fagus';

  // A browser may read an error about a body too: it had no CORS headers.
  if (!headers.vary) headers.vary = 'Origin';

  // An answer without content has no length, says RFC 9110.
  if (answer.status === 204) headers['content-length'] = undefined;

  // The document no longer speaks of Chromium, and says what is no redaction.
  if (name.startsWith('OpenAPI document') || name === 'docs script') {
    other();
    const text = typeof body === 'string' ? body : JSON.stringify(body);
    const now = warned(text.replaceAll(' through the private Chromium worker', ''));
    answer.body = typeof body === 'string' ? now : JSON.parse(now);
  }
  // The files of the docs page have a tag, and no date.
  if (name === 'docs style') {
    other();
    headers['last-modified'] = undefined;
    headers['accept-ranges'] = undefined;
  }

  // Was a 500 with the words of a TypeError.
  if (name === 'no body to render') {
    other();
    answer.status = 400;
    answer.body = {
      type: 'about:blank',
      title: 'Validation failed',
      status: 400,
      detail: 'One or more fields failed validation',
      instance: '/api/v1/render/html',
      errors: [
        {
          expected: 'object',
          code: 'invalid_type',
          path: [],
          message: 'Invalid input: expected object, received undefined',
        },
      ],
    };
  }

  // Names with accents were stored and returned as `rÃ©.pdf`.
  if (name === 'an upload with a path and an accent') {
    other();
    body.originalName = 'ré.pdf';
  }

  // The words of another PDF library.
  if (name === 'a file that is no PDF') {
    other();
    body.detail = undefined;
  }
  return answer;
}
