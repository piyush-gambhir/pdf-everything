/**
 * Tests that replace the renderer of the Chromium worker with a function of their own, or read its
 * log in the same process, and the test here that shows the same behaviour from outside.
 */
export const SKIPPED: Record<string, string> = {
  'reports readiness once the shared browser is up': 'render.rs: guards_only_the_render_routes',
  'is not ready while Chromium fails to start': 'there is no browser to start here',
  'renders HTML through the explicit route': 'render.rs: renders_and_logs_without_the_document',
  'renders Markdown through the explicit route': 'render.rs: renders_and_logs_without_the_document',
  'passes only validated page settings': 'render.rs: page_settings_reach_the_renderer',
  'accepts template and title on the Markdown route': 'render.rs: page_settings_reach_the_renderer',
  'answers a (page_limit_exceeded|output_too_large|render_timeout) render':
    'render.rs: keeps_its_limits, a_document_past_its_time_is_ended_and_the_next_one_works',
  'refuses a render past the cap':
    'render.rs: refuses_a_render_past_the_cap_and_frees_the_place_of_a_client_that_leaves',
  'never refuses renders sent one at a time': 'render.rs: never_refuses_renders_sent_one_at_a_time',
  'cancels the render and frees its slot':
    'render.rs: refuses_a_render_past_the_cap_and_frees_the_place_of_a_client_that_leaves',
  'does not cancel a render that was answered': 'render.rs: renders_and_logs_without_the_document',
  'writes one JSON line per render': 'render.rs: renders_and_logs_without_the_document',
};
