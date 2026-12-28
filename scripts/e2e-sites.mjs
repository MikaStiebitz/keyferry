// Fake websites for the end-to-end test, built like the ones that gave trouble.
const HEAD = (title) => `<!doctype html><title>${title}</title><style>body{min-height:3000px}</style>
  <script>
    // What gets past Keyferry on its way to the clipboard.
    globalThis.leaked = 0;
    Clipboard.prototype.writeText = function (text) { leaked += 1; return Promise.resolve(); };
    const at = (id) => document.getElementById(id);
    const soon = (action) => setTimeout(action, 300);
    const key = async () => (await fetch('/key')).json();
    const made = (form) => fetch('/form', { method: 'POST', body: JSON.stringify(form) });
  </script>`;

export const sites = {
  // Like Stripe: a button opens a window, which first asks what the key is for.
  '/apikeys': `${HEAD('API keys')}<h1>API keys</h1><button id="open">Create secret key</button><div id="window"></div>
    <script>
      const state = { opened: 0, clicks: 0 };
      const show = (html) => { at('window').innerHTML = '<div role="dialog" aria-modal="true">' + html + '</div>'; };
      at('open').onclick = () => { state.opened += 1; soon(() => {
        show('<h2>Choose how you will use this key</h2><div id="cards"></div><button id="close">Cancel</button><button id="next" disabled>Continue</button>');
        for (const [name, more] of [['Building your own integration', 'You write the code that talks to us'], ['Providing this key to another website', 'A tool asks for it'], ['Providing this key to an AI agent', 'Let it act for you']]) {
          const card = document.createElement('button');
          card.setAttribute('aria-pressed', 'false');
          card.innerHTML = '<div>' + name + '</div><p>' + more + '</p>';
          card.onclick = () => { state.use = name; at('cards').querySelectorAll('button').forEach((one) => one.setAttribute('aria-pressed', one === card)); at('next').disabled = false; };
          at('cards').append(card);
        }
        at('close').onclick = () => { at('window').innerHTML = ''; };
        at('next').onclick = () => soon(() => {
          show('<h2>Create a secret key</h2><label>Key name <input id="n" required></label><button id="go">Create</button>');
          at('go').onclick = async () => {
            state.clicks += 1; state.name = at('n').value;
            const { show: value } = await key();
            await made(state);
            soon(() => show('<h2>Save your key</h2><p>You can see it only once.</p><code>' + value + '</code><button>Copy</button><button>Done</button>'));
          };
        });
      }); };
    </script>`,

  // Like Cloudflare: a form of two pages, then a key without any shape and a button
  // to copy it. The page draws its form again and again.
  '/profile/api-tokens': `${HEAD('API Tokens')}<h1>Create Custom Token</h1><div id="root"></div>
    <script>
      const state = { name: '', access: '', clicks: 0 };
      const first = () => {
        const { activeElement } = document; const had = activeElement?.id;
        at('root').innerHTML = '<label>Token name <input id="n"></label><fieldset><legend>Access</legend><label><input type="radio" name="a" value="Read">Read</label><label><input type="radio" name="a" value="Edit">Edit</label></fieldset><button id="next">Continue to summary</button><a href="/elsewhere">Docs</a>';
        at('n').value = state.name; at('n').oninput = () => { state.name = at('n').value; };
        document.querySelectorAll('[name=a]').forEach((one) => { one.checked = one.value === state.access; one.onchange = () => { state.access = one.value; }; });
        at('next').onclick = () => { clearInterval(again); soon(second); };
        if (had) at(had)?.focus();
      };
      const again = setInterval(first, 900);
      const second = () => {
        at('root').innerHTML = '<h2>Summary</h2><p>' + state.access + '</p><button id="go">Create Token</button>';
        at('go').onclick = async () => {
          state.clicks += 1;
          const { copy } = await key();
          await made(state);
          soon(() => {
            at('root').innerHTML = '<h2>Your token</h2><div id="t">' + '•'.repeat(24) + '</div><button aria-label="Click to copy" id="c"><svg class="icon-copy"></svg></button><h3>Test it</h3><pre>curl example</pre><button id="c2">Copy</button>';
            at('c').onclick = () => navigator.clipboard.writeText(copy);
            at('c2').onclick = () => navigator.clipboard.writeText('curl https://api.example.com/verify');
          });
        };
      };
      first();
    </script>`,
  // Signing in leads somewhere else than one wanted to go.
  '/account/keys': `${HEAD('API keys')}<script>if (!sessionStorage.in) location.replace('/login');</script>
    <h1>API keys</h1><label>Name <input id="n"></label><button id="go">Create key</button><p id="out"></p>
    <script>at('go').onclick = async () => { const { show } = await key(); await made({ name: at('n').value }); at('out').textContent = show; };</script>`,
  '/login': `${HEAD('Sign in')}<h1>Sign in</h1><label>Password <input type="password" id="p"></label><button id="in">Sign in</button>
    <script>at('in').onclick = () => { sessionStorage.in = 1; location.assign('/home'); };</script>`,
  '/home': `${HEAD('Home')}<h1>Welcome back</h1><button>Create project</button>`,
  // Like the developer pages of Apple: the key comes as a file, only once, from a link
  // without an address, and the page shows its number.
  '/authkeys/add': `${HEAD('Certificates, Identifiers & Profiles')}<h1>Certificates, Identifiers &amp; Profiles</h1><div id="root"></div><a href="/elsewhere">All Keys</a>
    <script>
      const state = { name: '', push: false, clicks: 0 };
      const one = () => {
        at('root').innerHTML = '<h2>Register a New Key</h2><label>Key Name <input id="n"></label><label><input type="checkbox" id="c"> Push notifications</label><button id="next">Continue</button>';
        at('next').onclick = () => { state.name = at('n').value; state.push = at('c').checked; soon(two); };
      };
      const two = () => {
        at('root').innerHTML = '<h2>Register a New Key</h2><p>' + state.name + '</p><button id="go">Register</button>';
        at('go').onclick = async () => { state.clicks += 1; await made(state); location.assign('/authkeys/review/ABC123DEF4'); };
      };
      one();
    </script>`,
  '/authkeys/review/ABC123DEF4': `${HEAD('Certificates, Identifiers & Profiles')}<h1>Certificates, Identifiers &amp; Profiles</h1>
    <h2>Download Your Key</h2><p>It cannot be downloaded again.</p><p>Key ID</p><p>ABC123DEF4</p><a id="get" class="button" tabindex="0">Download</a><button>Done</button><a href="/elsewhere">All Keys</a>
    <script>at('get').onclick = () => {
      if (at('get').dataset.done) return; at('get').dataset.done = 1;
      const link = document.createElement('a'); link.href = '/download'; link.download = ''; document.body.append(link); link.click(); link.remove();
    };</script>`,
  // Like GitHub: it wants to know once more who is there, at the same address and without
  // any field.
  '/apps/secret': `${HEAD('Shop')}<div id="root"></div>
    <script>
      const form = () => {
        at('root').innerHTML = '<h1>API keys</h1><label>Name <input id="n"></label><button id="go">Create key</button><p id="out"></p>';
        at('go').onclick = async () => { const { show } = await key(); await made({ name: at('n').value }); at('out').textContent = show; };
      };
      at('root').innerHTML = '<h1>Confirm access</h1><p>Signed in as someone</p><button id="in">Use passkey</button><button>Use your app</button>';
      at('in').onclick = () => soon(form);
    </script>`,

  '/elsewhere': `${HEAD('Docs')}<h1>Docs</h1><p>Nothing here.</p>`,

  // Like the S3 keys of R2: two values that belong together.
  '/r2/tokens': `${HEAD('R2 tokens')}<h1>Create API token</h1><label>Token name <input id="n"></label><button id="go">Create API Token</button><div id="root"></div>
    <script>
      let clicks = 0;
      at('go').onclick = async () => {
        clicks += 1;
        const { id, secret, later } = await key();
        await made({ clicks });
        at('go').remove(); at('n').parentElement.remove();
        const block = '<div><h3>Access Key ID</h3><code>' + id + '</code></div>';
        at('root').innerHTML = '<div><h3>Token value</h3><code>' + id.split('').reverse().join('') + '</code></div>' + (later ? '<div id="more">Details</div>' : block) + '<div><h3>Secret Access Key</h3><code>' + secret + '</code></div>';
        if (later) at('more').onclick = () => { at('more').outerHTML = block; };
      };
    </script>`,
};
