"""A strict structural check for the pages the server makes (a stand-in for an HTML validator, which the build machine does not have).

It reports what a browser would silently repair, because a repaired page is not the page that was written: unclosed or stray
tags, wrong nesting (a block inside <p>, <li> outside a list, <a> in <a>, <form> in <form>, cells outside a row), duplicate ids,
labels pointing nowhere, pictures without alt text, bare ampersands, javascript: links, and a missing doctype / title / charset.
"""
import re
from html.parser import HTMLParser

VOID = {"meta", "link", "img", "input", "br", "hr", "area", "base", "col", "source", "wbr"}
BLOCK = {"div", "p", "ul", "ol", "li", "table", "pre", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "main", "footer", "nav",
         "section", "blockquote", "dl", "thead", "tbody", "tr", "td", "th"}
INLINE_ONLY = {"p", "span", "b", "i", "em", "strong", "code",   # (<a> is transparent in HTML5: a card may hold blocks, a paragraph may not)
                "label", "button", "h1", "h2", "h3", "h4", "h5", "h6"}
PARENTS = {"li": {"ul", "ol"}, "tr": {"table", "thead", "tbody", "tfoot"}, "td": {"tr"}, "th": {"tr"}, "thead": {"table"},
           "tbody": {"table"}, "caption": {"table"}}
KNOWN = VOID | BLOCK | {"html", "head", "body", "title", "span", "b", "i", "em", "strong", "a", "code", "label", "button", "textarea",
                        "select", "option", "small", "caption", "tfoot", "style", "script", "noscript"}


class _P(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.stack, self.errors, self.ids, self.fors = [], [], set(), []
        self.seen = set()
        self.doctype = False

    def err(self, msg):
        self.errors.append("line %d: %s" % (self.getpos()[0], msg))

    def handle_decl(self, decl):
        self.doctype = decl.strip().lower() == "doctype html"

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        self.seen.add(tag)
        if tag not in KNOWN:
            self.err("unknown element <%s>" % tag)
        names = [k for k, _ in attrs]
        if len(names) != len(set(names)):
            self.err("<%s> repeats an attribute" % tag)
        open_tags = [t for t in self.stack]
        if tag in PARENTS and (not open_tags or open_tags[-1] not in PARENTS[tag]):
            self.err("<%s> inside <%s>" % (tag, open_tags[-1] if open_tags else "nothing"))
        if open_tags and open_tags[-1] in ("ul", "ol") and tag != "li":
            self.err("<%s> directly inside <%s>" % (tag, open_tags[-1]))
        if open_tags and open_tags[-1] in ("table", "tbody", "thead", "tr") and tag not in PARENTS:
            self.err("<%s> directly inside <%s>" % (tag, open_tags[-1]))
        for outer in open_tags:
            if outer in INLINE_ONLY and tag in BLOCK:
                self.err("block <%s> inside inline/paragraph <%s>" % (tag, outer))
                break
        if tag == "a" and "a" in open_tags:
            self.err("<a> inside <a>")
        if tag == "form" and "form" in open_tags:
            self.err("<form> inside <form>")
        if tag == "li" and open_tags and open_tags[-1] == "li":
            self.err("<li> inside <li>")
        if "id" in a:
            if a["id"] in self.ids:
                self.err("duplicate id %r" % a["id"])
            self.ids.add(a["id"])
        if tag == "label" and "for" in a:
            self.fors.append(a["for"])
        if tag == "img" and "alt" not in a:
            self.err("<img> without alt")
        for k in ("href", "src", "action"):
            if (a.get(k) or "").strip().lower().startswith(("javascript:", "data:text/html")):
                self.err("%s=%r" % (k, a[k][:30]))
        if tag not in VOID:
            self.stack.append(tag)

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID and self.stack and self.stack[-1] == tag:
            self.stack.pop()

    def handle_endtag(self, tag):
        if tag in VOID:
            self.err("end tag </%s> for a void element" % tag)
        elif not self.stack:
            self.err("stray </%s>" % tag)
        elif self.stack[-1] == tag:
            self.stack.pop()
        else:
            self.err("</%s> closes while <%s> is open" % (tag, self.stack[-1]))
            if tag in self.stack:
                while self.stack and self.stack.pop() != tag:
                    pass


def check(page, need_document=True):
    """-> list of problems (empty = fine)."""
    p = _P()
    p.feed(page)
    p.close()
    errs = list(p.errors)
    errs += ["<%s> is never closed" % t for t in p.stack]
    if need_document:
        if not p.doctype:
            errs.append("no <!doctype html>")
        for t in ("html", "head", "title", "body", "meta"):
            if t not in p.seen:
                errs.append("no <%s>" % t)
        if not re.search(r'<meta charset="utf-8">', page, re.I):
            errs.append("no charset declaration")
        if not re.search(r'<html lang="[a-z-]+"', page):
            errs.append("<html> without lang")
        if re.search(r"<title>\s*</title>", page):
            errs.append("empty title")
    for f in p.fors:
        if f not in p.ids:
            errs.append("label for=%r points at nothing" % f)
    for m in re.finditer(r"&(?!(?:#[0-9]+|#x[0-9a-fA-F]+|[A-Za-z][A-Za-z0-9]*);)", page):
        errs.append("bare ampersand near %r" % page[max(0, m.start() - 20):m.start() + 20])
    return errs
