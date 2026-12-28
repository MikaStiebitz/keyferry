'use strict';

// Which buttons lead to a key, and which ones Keyferry never presses, whatever a
// request asks for.
globalThis.KeyferryButtons = (() => {
  const Dom = globalThis.KeyferryDom;
  // The button that creates the key.
  const CREATE = /\b(generate|create|issue|register|registrieren|erstellen|erzeugen|generieren)\b/i;
  const ADD = /\b(add|new|hinzufügen|anlegen|neue[rsn]?)\b/i;
  const KEY = /\b(tokens?|(api|access|secret)?[ -]?keys?|secrets?|credentials?|schlüssel|apikeys?)\b/i;
  // Without a word about keys, "Create" could be a project or a team.
  const BARE = /^(create|generate|issue|register|registrieren|erstellen|erzeugen|generieren)( (new|now|neu|jetzt))?$/i;
  // The one that goes on to the next page of a form.
  const ONWARD = /^(next|continue|proceed|review|weiter|fortfahren)\b/i;
  // Buttons on the way there, if the agent names them.
  const STEP = /\b(next|continue|proceed|review|weiter|fortfahren|advanced|erweitert|more|mehr|configure|select|choose|auswählen|custom|classic|granular|restricted|standard|template|api|developers?|settings|einstellungen|permissions?|berechtigungen|scopes?|get started|integrations?|submit|finish|save|speichern)\b/i;
  // Some keys come as a file. The second one is clear enough without a hint of the agent.
  const DOWNLOAD = /\b(download|herunterladen)\b/i;
  const FILE = /^(download|herunterladen)$|^download\b.*\b((api|secret|private|auth)?[ -]?keys?|credentials?|certificates?|secrets?|tokens?|json|pem|p8|p12)\b|\b(schlüssel|zertifikat|profil)\b.*\bherunterladen$|^download\b.*\bprofile$/i;
  const OTHER_FILE = /\b(public|öffentlich\w*|sample|example|beispiel|docs?|documentation|app|sdk|cli|extension|invoice|rechnung|report|logs?)\b/i;
  const NEVER = /\b(passkeys?|(security|hardware) keys?|sicherheitsschlüssel|delete|remove|revoke|cancel|pay|payment|billing|buy|order|purchase|checkout|transfer|upgrade|downgrade|subscribe|unsubscribe|invite|disable|deactivate|turn off|rotate|roll|regenerate|reset|publish|deploy|accept|agree|authorize|approve|grant|confirm|log ?out|sign ?out|disconnect|uninstall|archive|send|share|reveal|show|copy|export|leave|activate|enable|trial|join|donate|make (it |this )?public|anzeigen|kopieren|löschen|entfernen|widerrufen|abbrechen|bezahlen|kaufen|kündigen|deaktivieren|zurücksetzen|abmelden|zustimmen|akzeptieren|bestätigen|verlassen|aktivieren|einschalten|beitreten|teilen|veröffentlichen|testversion|probeabo)(?![a-zäöüß])/i;
  const COPY = /^(copy|kopieren)$|^copy\b.*\b(clipboard|key|token|secret|value|password|id|credentials?)$|\bkopieren$/i;
  const COOKIES = /\b(cookies?|consent|datenschutz)\b/i;
  const REAL = 'button,input[type=submit],[role=button]';
  const PRESSABLE = `${REAL},input[type=button],[role=tab],[role=menuitem],summary,a[href]`;
  const AROUND = 'dialog,[role=dialog],[role=alertdialog],[aria-modal=true]';
  const PAYMENT = 'input[autocomplete^=cc-],iframe[src*="js.stripe.com"]';
  const LONGEST = 60;

  const bare = (host) => host.replace(/^www\./, '');
  const words = (path) => path.replace(/[^a-z]+/gi, ' ');

  // What a human would call it. A card goes by its title.
  function label(button) {
    if (button.value && button.matches('input')) return button.value.trim();
    const lines = globalThis.KeyferryForm.wording(button, '\n').split('\n').map((line) => line.replace(/\s+/g, ' ').trim()).filter(Boolean);
    const whole = lines.join(' ');
    return (whole.length > LONGEST ? lines[0] : whole) || (button.getAttribute('aria-label') ?? button.getAttribute('title') ?? '').trim();
  }

  const enabled = (button) => !button.disabled && button.getAttribute('aria-disabled') !== 'true';
  const harmless = (button) => Dom.visible(button) && label(button) !== '' && label(button).length <= LONGEST &&
    !NEVER.test(label(button)) && !Dom.closest(button, `form,${AROUND}`)?.querySelector(PAYMENT);
  const usable = (button) => enabled(button) && harmless(button);

  // The window that lies on top of the page.
  const top = () => Dom.all(document, AROUND).filter((dialog) => Dom.visible(dialog) &&
    dialog.getClientRects().length && !COOKIES.test(dialog.textContent)).at(-1);

  // Whether this part of the page is about keys at all.
  function aboutKeys(area = top()) {
    if (KEY.test(words(location.pathname)) || KEY.test(document.title)) return true;
    return [...(area ?? document).querySelectorAll('h1,h2,h3,[role=heading]')].some((node) => KEY.test(node.textContent));
  }

  // `last` is the last button that the agent named: then it means that one.
  function creators(root = document, fits = usable, last = undefined) {
    const all = Dom.all(root, REAL).filter(fits);
    const clear = all.filter(creates);
    if (clear.length) return clear;
    // Just "Create" will do where everything is about keys.
    return aboutKeys() ? all.filter((button) => BARE.test(label(button)) || (CREATE.test(label(button)) && last && named([button], last).length)) : [];
  }

  const creates = (button) => (CREATE.test(label(button)) || ADD.test(label(button))) && KEY.test(label(button));

  function named(elements, name) {
    const wanted = Dom.plain(name);
    const exact = elements.filter((element) => Dom.plain(label(element)) === wanted);
    return exact.length ? exact : elements.filter((element) => Dom.plain(label(element)).startsWith(`${wanted} `));
  }

  // Where to look for a button, the likeliest place first: the window on top, the form
  // that was filled in, the whole page. What lies behind a window is out of reach.
  function places(scope) {
    const window = top();
    if (window?.matches('[aria-modal=true],:modal')) return [window];
    return [window, scope, document].filter(Boolean);
  }
  function nearest(look, scope) {
    for (const place of places(scope)) {
      const found = look(place);
      if (found.length) return found;
    }
    return [];
  }

  // Cards that are nothing but a box with a hand as the mouse pointer.
  function cards() {
    const area = top() ?? document.querySelector('main') ?? document.body;
    const hand = (element) => getComputedStyle(element).cursor === 'pointer';
    return Dom.all(area, 'div,li,section,article').slice(0, 3000)
      .filter((element) => hand(element) && !hand(element.parentElement ?? document.body) && !element.querySelector(`${PRESSABLE},input,select,textarea`));
  }

  // A choice with a title and an explanation, or one of several tabs.
  const choice = (button) => button.matches('[role=tab]') ||
    globalThis.KeyferryForm.wording(button, '\n').split('\n').filter((line) => line.trim()).length > 1;

  // Whether a link stays on this website and leads to nothing that Keyferry never does.
  function leads(link, host) {
    try {
      const url = new URL(link.href, location.href);
      return url.protocol === 'https:' && bare(url.hostname) === bare(host) && !NEVER.test(words(decodeURI(url.pathname)));
    } catch {
      return false;
    }
  }

  // What gives a file: also links without an address, and ones to data in the page.
  function downloads(host = location.hostname) {
    const area = top();
    const gives = (element) => usable(element) && DOWNLOAD.test(label(element)) && (!area || Dom.holds(area, element)) &&
      (!element.matches('a[href]') || /^(blob|data|javascript):/i.test(element.href) || leads(element, host));
    const all = Dom.all(document, `${PRESSABLE},a`).filter(gives);
    return (all.length ? all : cards().filter(gives)).filter((element, at, list) => !list.some((other) => other !== element && element.contains(other)));
  }

  // The one that gives the key as a file. `sure` if the page says so itself.
  function file(host, fits = () => true) {
    const found = downloads(host).filter((element) => FILE.test(label(element)) && !OTHER_FILE.test(label(element)) && fits(element));
    if (found.length !== 1) return undefined;
    const heads = [...(top() ?? document).querySelectorAll('h1,h2,h3,[role=heading]')].map((node) => node.textContent);
    const sure = KEY.test(label(found[0])) || heads.some((text) => DOWNLOAD.test(text) && (KEY.test(text) || /\b(certificate|profile|zertifikat|profil)\b/i.test(text)));
    return { button: found[0], sure };
  }

  return {
    REAL, label, downloads, file, usable, aboutKeys, named, creates, creators, top,

    // The one button that creates the key, if that is clear. `names` are the buttons that
    // the agent named, the last one first.
    creator(scope, names = [], fits = usable) {
      const found = nearest((place) => creators(place, fits, names[0]), scope);
      if (found.length <= 1) return found[0];
      const hits = [...new Set(names.flatMap((name) => named(found, name)))];
      if (hits.length === 1) return hits[0];
      const submit = found.filter((button) => button.type === 'submit' && button.form);
      return submit.length === 1 ? submit[0] : undefined;
    },

    // "Next", if there is just one.
    onward(scope) {
      const found = nearest((place) => Dom.all(place, REAL).filter((button) => usable(button) && ONWARD.test(label(button))), scope);
      return found.length === 1 ? found[0] : undefined;
    },

    // Everything that may lead on, the likeliest first: buttons by their label, links
    // to a page of the same website.
    steps(host) {
      const about = aboutKeys();
      const rank = (element) => [CREATE, ADD, KEY, ONWARD, STEP].filter((list) => list.test(label(element))).length;
      const area = top();
      const boxes = about ? cards() : [];
      const files = downloads(host);
      return [...new Set([...Dom.all(document, PRESSABLE), ...boxes, ...files])].filter(usable).filter((element) => {
        if (area && !Dom.holds(area, element)) return false;
        if (files.includes(element)) return true;
        if (element.matches('a[href]')) return rank(element) > 0 && leads(element, host);
        return rank(element) > 0 || (about && (boxes.includes(element) || choice(element)));
      }).map((element) => [element, rank(element)]).sort((one, two) => two[1] - one[1]).map(([element]) => element);
    },

    // Buttons that would create the key, but do not react yet.
    waiting: () => creators(document, (button) => harmless(button) && !enabled(button)),

    copies: () => Dom.all(document, `${REAL},clipboard-copy,a`).filter((button) => enabled(button) && Dom.visible(button) &&
      ([button.textContent, button.getAttribute('aria-label'), button.getAttribute('title')].some((text) => COPY.test((text ?? '').trim())) ||
        button.matches('clipboard-copy') || (!button.textContent.trim() && (button.matches('[class*=copy i],[class*=clipboard i],[data-testid*=copy i]') ||
          button.querySelector('svg[class*=copy i],svg[class*=clipboard i],svg[data-icon*=copy i]'))))),
  };
})();
