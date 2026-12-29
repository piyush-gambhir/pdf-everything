/** Tests that read or replace the inside of the Chromium worker (its mocked renderer or log). */
export const SKIPPED = [
  'is not ready while Chromium fails to start',
  'reports readiness once the shared browser is up',
  'renders HTML through the explicit route',
  'renders Markdown through the explicit route',
  'passes only validated page settings',
  'accepts template and title on the Markdown route',
  'answers a (page_limit_exceeded|output_too_large|render_timeout) render',
  'refuses a render past the cap',
  'never refuses renders sent one at a time',
  'cancels the render and frees its slot',
  'does not cancel a render that was answered',
  'writes one JSON line per render',
];
