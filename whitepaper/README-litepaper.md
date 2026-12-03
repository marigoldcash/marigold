# The litepaper, and how to change it

One document, eight languages, three copies, two repositories. `marigold-litepaper.md` is the master; everything else follows from it.

| file | what it is | how it stays in step |
|---|---|---|
| `marigold-litepaper.md` | the English text master | you edit this |
| `translations/marigold-litepaper.<lang>.md` | the same document in another language | a translator edits this |
| `translations/chrome.json` | the words that belong to the design, not the text: headline, strapline, buttons, footer, the lowercase kickers — in every language, English included | you edit this |
| `litepaper-web.html` | the English web page, the one whose design a person edits | **rewritten** by `sync-litepaper.py` |
| `litepaper-web.<lang>.html` | the same page in each other language, at its own address | **written** by `sync-litepaper.py` from the English page |
| `litepaper-brochure.html` | print source for the PDF (English) | **checked** by `sync-litepaper.py` |
| `marigold-litepaper.pdf` | the download (English) | built by `build-litepaper-pdf.sh` |
| `marigoldcash.github.io:litepaper/` | what the public sees | copied, see below |

## Changing the text

```sh
$EDITOR marigold-litepaper.md      # 1. the words, only here
./sync-litepaper.py                # 2. web page follows; brochure reports
./build-litepaper-pdf.sh           # 3. rebuild the PDF
./sync-litepaper.py --check        # 4. must be clean before publishing
```

A change to the English master leaves the seven translations saying the old thing. The sync cannot detect that — it only checks *shape* — so a text change means either retranslating the affected blocks or accepting that the other languages lag, deliberately and briefly.

Then publish, from a checkout of `marigoldcash/marigoldcash.github.io`:

```sh
cp litepaper-web.html      <pages>/litepaper/index.html
for l in es de fr it pt ru zh; do mkdir -p <pages>/$l/litepaper && cp litepaper-web.$l.html <pages>/$l/litepaper/index.html; done
cp marigold-litepaper.pdf  <pages>/litepaper/marigold-litepaper.pdf
```

## One address per language

Each language is its own page: `marigold.cash/litepaper/` is English, `marigold.cash/es/litepaper/` Spanish, and so on. A search engine can find each one, and a link shared in a chat previews in its language. The day/night toggle, the language picker and the first-visit choice of language belong to the site's shared chrome, stamped onto these pages by `tools/chrome.py` in the site repository: the picker goes to the same page in the other language, a choice is remembered, and on a first visit the browser's language decides. Old links from when every language lived in one page, `/litepaper/?lang=de#phone-de`, still land on the right section of the German page.

## Adding a language

1. Translate `marigold-litepaper.md` into `translations/marigold-litepaper.<lang>.md`, keeping **the same shape**: the same number of headings, paragraphs and list items, in the same order, with the same `**bold**` spans. The generator maps block *n* of the translation onto block *n* of the English markup, so shape is the contract. `./sync-litepaper.py` reports a translation whose shape has drifted and leaves that language out of the page rather than writing it in broken.
2. Add a block for it in `translations/chrome.json` — copy the English one and translate every value. Kickers are keyed by the **English** heading they sit above, so a reworded heading shows up as a missing kicker instead of silently keeping one that no longer fits.
3. Add the language to the site's tools (`LANGS` in `tools/i18n.py` and the picker in `tools/topbar.html` in the site repository).
4. Run `./sync-litepaper.py`. The new language is written to `litepaper-web.<lang>.html`, stamped out of the English page; copy it to the site and run its chrome tool.

The PDF stays English, which is why every other language's download button says so.

## Why the brochure is checked and not rewritten

The web page renders the markdown almost one for one, so it can be rewritten safely. The brochure does not: it restructures the same words into a two-column economics table, numbered "props", a latency comparison drawn as chips, and pull-quote plates with hand-placed line breaks and gold emphasis. Rewriting it positionally would fight the design and could silently damage a published document, so `sync-litepaper.py` reports what it is missing and a person places it.

Both paths catch the failure that matters — the website and the PDF quietly saying different things.

## What the report means

- **MISSING** — the master says something this file does not. Real drift; fix it.
- **SHAPE** — a translation no longer has the master's block structure. It is left out of the page until it does.
- **EDITORIAL** — text in the file that is not in the master: the cover strapline, the date line, a pull-quote that rearranges a sentence. Expected, and listed so a new one is never mistaken for content.

`PRINT_OMITS` in the script records blocks the print design deliberately drops — currently just the closing section's heading, which the back cover styles as a statement without repeating it. Reviewed exceptions, not silent tolerance.
