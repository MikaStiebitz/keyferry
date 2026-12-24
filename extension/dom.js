'use strict';

// Looks at a page the way a human sees it: also into web components and into
// frames of the same website.
globalThis.KeyferryDom ??= (() => {
  let known; // { root, roots }, for one pass over the page

  const shadow = (element) => {
    try {
      return globalThis.chrome?.dom?.openOrClosedShadowRoot?.(element) ?? element.shadowRoot;
    } catch {
      return element.shadowRoot;
    }
  };
  const within = (frame) => {
    try {
      return frame.contentDocument?.body ? frame.contentDocument : null;
    } catch {
      return null;
    }
  };

  function collect(root, roots = []) {
    roots.push(root);
    for (const element of root.querySelectorAll('*')) {
      if (element.localName.includes('-') || element.shadowRoot) {
        const inner = shadow(element);
        if (inner) collect(inner, roots);
      } else if (element.localName === 'iframe') {
        const inner = within(element);
        if (inner) collect(inner, roots);
      }
    }
    return roots;
  }

  const roots = (root) => (known?.root === root ? known.roots : collect(root));

  // The element around it, also out of a web component.
  const parent = (node) => node.parentElement ?? node.getRootNode?.().host ?? null;

  return {
    parent,
    roots,
    // Like contains(), also for what is in a web component.
    holds(outer, node) {
      for (let at = node; at; at = parent(at)) if (at === outer) return true;
      return false;
    },
    // Searching for web components takes a moment, so once per pass is enough.
    refresh(root) { known = { root, roots: collect(root) }; },
    all: (root, selector) => roots(root).flatMap((part) => [...part.querySelectorAll(selector)]),
    closest(element, selector) {
      for (let at = element; at; at = at.getRootNode().host) {
        const hit = at.closest(selector);
        if (hit) return hit;
      }
      return null;
    },
    // The visible texts that fit, each by itself: right next to a key there is often a
    // button, and the two would read like one word.
    texts(root, pattern) {
      const found = [];
      for (const part of roots(root)) {
        const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
          let text = node.nodeValue;
          while (node.nextSibling?.nodeType === 3) {
            node = walker.nextNode();
            text += node.nodeValue;
          }
          const hits = text.match(pattern);
          if (hits && !/^(script|style|noscript|template)$/i.test(node.parentElement?.tagName) &&
            (node.parentElement?.checkVisibility({ visibilityProperty: true }) ?? true)) found.push(...hits);
        }
      }
      return found;
    },
    visible: (element) => element.checkVisibility({ visibilityProperty: true }),
    plain: (text) => (text ?? '').replace(/[\s*:]+/g, ' ').trim().toLowerCase(),
    // Self-made controls listen to different events. The first way is all of a real
    // click, then a plain one, then the keyboard.
    press(element, way = 0) {
      if (way === 1) {
        element.click();
        return;
      }
      if (way === 2) {
        element.focus?.({ preventScroll: true });
        for (const type of ['keydown', 'keyup']) {
          element.dispatchEvent(new KeyboardEvent(type, { key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true, cancelable: true, composed: true }));
        }
        return;
      }
      const at = { bubbles: true, cancelable: true, composed: true, button: 0 };
      const mouse = { ...at, pointerId: 1, pointerType: 'mouse', isPrimary: true };
      element.dispatchEvent(new PointerEvent('pointerdown', { ...mouse, buttons: 1 }));
      element.dispatchEvent(new MouseEvent('mousedown', { ...at, buttons: 1 }));
      element.dispatchEvent(new PointerEvent('pointerup', mouse));
      element.dispatchEvent(new MouseEvent('mouseup', at));
      element.click();
    },
  };
})();
