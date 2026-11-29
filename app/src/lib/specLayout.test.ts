import { beforeEach, describe, expect, it } from "vitest";
import { resetProseCounter, structureBody, structureSpec } from "./specLayout";

const count = (html: string, needle: string) => html.split(needle).length - 1;
/** The fixture is multi-line: compare structure across the newlines it keeps. */

/** A prose paragraph as structureBody now emits it (translation marker + source text). */
beforeEach(() => resetProseCounter());

function prose(index: number, text: string, inner = text, extra = ""): string {
  return `<p${extra} data-prose="${index}" data-source="${text}">${inner}</p>`;
}

describe("structureBody", () => {
  it("turns '1> …' procedural steps into a numbered list that keeps its own numbers", () => {
    const out = structureBody(
      "<p>The UE shall:</p><p>1&gt; if the timer is running:</p><p>2&gt; stop the timer.</p><p>Done.</p>",
    );
    expect(out).toContain('<ol class="clause-list steps">');
    // steps are prose too: each one carries an index (the step marker stays outside the source text)
    expect(out).toContain(
      `<li class="step" data-step="1" data-prose="1" data-source="if the timer is running:"><span class="step-n">1&gt;</span> if the timer is running:</li>`,
    );
    expect(out).toContain(
      `<li class="step" data-step="2" data-prose="2" data-source="stop the timer."><span class="step-n">2&gt;</span> stop the timer.</li>`,
    );
    // the paragraph after the steps leaves the list
    expect(out.endsWith(`</ol>${prose(3, "Done.")}`)).toBe(true);
  });

  it("turns dash bullets into a list but leaves dashes that are minus signs alone", () => {
    const out = structureBody(
      "<p>the radio related information:</p><p>- the plmn-IdentityList;</p><p>- the trackingAreaCodeList.</p><p>-107 dBm is the limit.</p>",
    );
    expect(out).toContain('<ul class="clause-list bullets">');
    expect(count(out, "<li")).toBe(2);
    // short list entries are below the translation threshold: indexed but with no source, so nothing is sent
    // both bullets are indexed (the leading paragraph is 0), whatever their length
    expect(out).toContain('<li data-prose="1" data-source="the plmn-IdentityList;">the plmn-IdentityList;</li>');
    expect(out).toContain('<li data-prose="2" data-source="the trackingAreaCodeList.">the trackingAreaCodeList.</li>');
    expect(out).toContain(prose(3, "-107 dBm is the limit."));
  });

  it("wraps a picture and the caption that follows it into a figure", () => {
    const out = structureBody(
      '<p><img src="media/media/image5.png" /></p><p>Figure 4.2.1.2-1: State transitions, including inter-RAT</p><p>Next.</p>',
    );
    expect(out).toContain(`<figure class="spec-figure">${prose(0, "", '<img src="media/media/image5.png" />')}`);
    expect(out).toContain('<figcaption>Figure <span class="caption-no">4.2.1.2-1</span>: State transitions, including inter-RAT</figcaption></figure>');
    expect(out.endsWith(prose(1, "Next."))).toBe(true);
  });

  it("keeps a caption that does not follow a picture as a plain caption line", () => {
    const out = structureBody("<p>Table 4.2.2.1-1: SRB usage</p>");
    expect(out).toContain('<p class="caption">Table <span class="caption-no">4.2.2.1-1</span>: SRB usage</p>');
    expect(out).not.toContain("<figure");
  });

  it("marks NOTE paragraphs", () => {
    const out = structureBody("<p>NOTE 1: The UE does not send the message.</p><p>NOTE: See clause 4.2.</p>");
    expect(out).toContain('<p class="note"><span class="note-label">NOTE 1:</span> The UE does not send the message.</p>');
    expect(out).toContain('<p class="note"><span class="note-label">NOTE:</span> See clause 4.2.</p>');
    // the label and the text are separated by exactly one space
    expect(out).not.toContain("</span>  ");
  });

  it("turns the Foreword's 'where:' symbol definitions into a definition list", () => {
    const out = structureBody(
      "<p>Version 16.22.0</p><p>where:</p><p>x the first digit:</p><p>1 presented to TSG for information;</p><p>y the second digit:</p><p>0 increased if a change requiring TSG approval is made;</p><p>This is the end.</p>",
    );
    expect(out).toContain('<p class="version-line">Version 16.22.0</p>');
    expect(out).toContain('<p class="lead-in">where:</p>');
    expect(out).toContain('<dl class="clause-defs"><dt>x</dt><dd>the first digit: <br />1 presented to TSG for information;</dd><dt>y</dt><dd>the second digit: <br />0 increased if a change requiring TSG approval is made;</dd></dl>');
    expect(out).toContain(prose(0, "This is the end."));
  });

  it("turns 'Term: definition' paragraphs into a terms list", () => {
    const out = structureBody(
      "<p><strong>PLMN:</strong> a Public Land Mobile Network.</p><p><strong>SRB:</strong> a signalling radio bearer.</p><p>Not a term.</p>",
    );
    expect(out).toContain('<dl class="clause-defs terms"><dt>PLMN</dt><dd>a Public Land Mobile Network.</dd><dt>SRB</dt><dd>a signalling radio bearer.</dd></dl>');
    expect(out).toContain(prose(0, "Not a term."));
  });
});

describe("structureSpec", () => {
  const HTML = `
<header><h1 class="title">3GPP TS 38.331 V16.22.0</h1></header>
<p>V16.22.0</p><p>Technical Specification</p>
<h1 class="unnumbered" id="contents"><br />Contents</h1>
<p>Foreword <a href="#foreword">5</a></p>
<p>1 Scope <a href="#scope">16</a></p>
<p>1.1 Relationship to other specifications <a href="#rel">16</a></p>
<h1 id="foreword"><br />Foreword</h1><p>This Technical Specification has been produced.</p>
<h1 id="scope"><br />1 Scope</h1><p>The present document specifies the NR RRC protocol.</p>
<h2 id="rel">1.1 Relationship to other specifications</h2><p>It is related.</p>
<p class="heading" id="annex-a-informative">Annex A (informative): Guidelines</p><h2 id="a1">A.1 Introduction</h2><p>Annex body.</p>
`;

  it("puts the cover and the printed table of contents on a title page", () => {
    const out = structureSpec(HTML);
    expect(out).toContain('<section class="titlepage">');
    expect(out).toContain('<h1 class="title">3GPP TS 38.331 V16.22.0</h1>');
    expect(out).toContain('<section class="toc" data-role="spec-toc"><h2 class="toc-heading">Contents</h2>');
    expect(out).toContain(
      '<p class="toc-line"><a href="#rel"><span class="toc-title">1.1 Relationship to other specifications</span><span class="toc-page">16</span></a></p>',
    );
    // the "Contents" heading itself is not printed as a clause
    expect(out).not.toContain('class="unnumbered"');
  });

  it("wraps the Foreword as front matter with its own heading", () => {
    const out = structureSpec(HTML);
    expect(out).toContain('<section class="front-matter foreword"><h1 id="foreword" class="front-heading">Foreword</h1>');
    // cover lines are a title page, not prose: they carry no index, so the Foreword paragraph is 0
    expect(out).not.toContain('data-prose="0" data-source="V16.22.0"');
    expect(out).toContain(prose(0, "This Technical Specification has been produced.") + "</section>");
    // the Foreword's printed TOC line is not repeated inside the section
    expect(out).not.toContain('<section class="front-matter foreword"><h1 id="foreword" class="front-heading">Foreword</h1><p>Foreword');
  });

  it("wraps every clause in a section that carries its number, split into number and title", () => {
    const out = structureSpec(HTML);
    expect(out).toContain(
      '<section class="clause" data-level="1" data-clause="1"><h1 id="scope" class="clause-heading"><span class="no">1</span> <span class="title">Scope</span></h1>' +
        prose(1, "The present document specifies the NR RRC protocol.") +
        "</section>",
    );
    expect(out).toContain(
      '<section class="clause" data-level="2" data-clause="1.1"><h2 id="rel" class="clause-heading"><span class="no">1.1</span> <span class="title">Relationship to other specifications</span></h2>',
    );
    // the leading <br /> pandoc leaves in headings is gone
    expect(out).not.toContain("<br />Contents");
  });

  it("turns an Annex paragraph heading into an annex banner that still matches by its full title", () => {
    const out = structureSpec(HTML);
    expect(out).toContain(
      '<section class="clause annex" data-level="1"><p id="annex-a-informative" class="clause-heading"><span class="no">Annex A (informative)</span> <span class="title">Guidelines</span></p>',
    );
    expect(out).toContain('<section class="clause" data-level="2" data-clause="A.1">');
  });

  it("keeps the document open and close balanced", () => {
    const out = structureSpec(HTML);
    expect(count(out, "<section")).toBe(count(out, "</section>"));
    expect(count(out, "<section")).toBe(7); // titlepage, toc, foreword, 1, 1.1, annex banner, A.1
  });

  it("returns the input untouched when it has no headings", () => {
    expect(structureSpec("<p>plain</p>")).toBe("<p>plain</p>");
    expect(structureSpec("")).toBe("");
  });
});
