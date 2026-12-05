// Called directly during a Copy button click. The embedded page can have an
// opaque origin, where the asynchronous Clipboard API is unavailable.
export async function copyChatText(text) {
  const previous = document.activeElement;
  const selection = window.getSelection();
  const ranges = selection ? Array.from({length:selection.rangeCount}, (_, i) => selection.getRangeAt(i).cloneRange()) : [];
  const field = document.createElement("textarea");
  field.readOnly = true;
  field.tabIndex = -1;
  field.style.cssText = "position:fixed;top:0;left:0;opacity:0;pointer-events:none";
  field.value = text;
  document.body.append(field);
  try {
    field.focus({preventScroll:true});
    field.select();
    if (document.execCommand("copy")) return;
  } catch {
    // Try the async API where the host supports it.
  } finally {
    field.remove();
    previous?.focus?.({preventScroll:true});
    if (selection && ranges.length) {
      selection.removeAllRanges();
      for (const range of ranges) selection.addRange(range);
    }
  }
  await navigator.clipboard.writeText(text);
}
