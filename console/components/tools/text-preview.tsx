import { useMemo, type ClipboardEvent } from "react"

// About 70 pages. Below this, one plain text node shows fast enough.
const PLAIN_LIMIT = 200_000
const BLOCK_SIZE = 20_000

/**
 * Shows extracted text. The browser lays out one long text in a single step,
 * which freezes the tab for seconds, so long text is split into blocks that are
 * only laid out when they come near the screen. The full text stays in the page
 * for search and copy, but Chrome exposes a block to screen readers only once
 * it is near the screen.
 */
export function TextPreview({ text }: { text: string }) {
  const blocks = useMemo(() => splitText(text), [text])
  const isSplit = blocks.length > 1

  return (
    <pre
      className="ui-caption max-h-96 overflow-auto rounded-xl bg-background p-4 font-mono whitespace-pre-wrap"
      onCopy={isSplit ? copyExactText : undefined}
    >
      {isSplit
        ? blocks.map((block, i) => (
            <div
              key={i}
              className="break-words [content-visibility:auto]"
              // Estimated height until first shown, to keep the scrollbar steady.
              style={{ containIntrinsicHeight: `auto ${countLines(block)}lh` }}
            >
              {block}
            </div>
          ))
        : text || "(no text extracted)"}
    </pre>
  )
}

/** Cuts only after a line break, so no line or character is ever split. */
function splitText(text: string): string[] {
  if (text.length <= PLAIN_LIMIT) return [text]
  const blocks: string[] = []
  let start = 0
  while (start < text.length) {
    const newline = text.indexOf("\n", start + BLOCK_SIZE)
    const end = newline === -1 ? text.length : newline + 1
    blocks.push(text.slice(start, end))
    start = end
  }
  return blocks
}

function countLines(block: string): number {
  return block.split("\n").length - (block.endsWith("\n") ? 1 : 0)
}

/**
 * Chrome can drop text when a selection starts in a block that is off screen,
 * so read the selected text from the page content instead.
 */
function copyExactText(event: ClipboardEvent<HTMLPreElement>) {
  const selection = window.getSelection()
  if (selection?.rangeCount !== 1) return
  const range = selection.getRangeAt(0)
  if (range.collapsed) return
  if (!event.currentTarget.contains(range.commonAncestorContainer)) return
  event.clipboardData.setData("text/plain", range.toString())
  event.preventDefault()
}
