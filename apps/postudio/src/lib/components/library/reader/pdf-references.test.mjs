import test from 'node:test';
import assert from 'node:assert/strict';
import { isCitationDestination, referenceAt, referenceDoi } from './pdf-references.ts';

const line = (y, str) => ({transform: [1,0,0,1,100,y], str, hasEOL:true});

test('named citation resolves to the numbered row near the destination, not an adjacent entry', () => {
 const result = referenceAt([line(614,'References'), line(596,'[1] Buck and Axel. A molecular ba-'), line(584,'sis. doi:10.1016/0092-8674(91)90418-X.'), line(564,'[2] Unrelated')], 608);
 assert.deepEqual(result, {text:'[1] Buck and Axel. A molecular basis. doi:10.1016/0092-8674(91)90418-X.', top:596, bottom:584});
 assert.equal(referenceDoi([{url:'http://dx.doi.org/10.1016/0092-8674(91)90418-X',rect:[353,581,502,592]}], result), '10.1016/0092-8674(91)90418-x');
 assert.equal(referenceDoi([{url:'https://doi.org.invalid/10.1016/0092-8674(91)90418-X',rect:[353,581,502,592]}], result), undefined);
 assert.equal(referenceDoi([{url:'https://doi.org/10.1016/0092-8674(91)90418-X',rect:[353,525,502,539]}], result), undefined);
});

test('no guessing a citation when source has no matching row or trusted destination shape', () => {
 assert.equal(isCitationDestination('cite.chem'), true);
 for (const value of ['section.1', 'javascript:foo', 'cite.foo bar', []]) assert.equal(isCitationDestination(value), false);
 assert.equal(referenceAt([line(596,'1 Unstructured reference')], 608), null);
 assert.equal(referenceAt([line(596,'[1] Distant reference')], 700), null);
});
