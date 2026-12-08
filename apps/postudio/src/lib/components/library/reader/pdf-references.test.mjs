import test from 'node:test';
import assert from 'node:assert/strict';
import { citationLabels, isCitationDestination, isInternalDestination, referenceAt, referenceDoi } from './pdf-references.ts';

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

test('internal equation and figure destinations are inert PDF targets, not external actions', () => {
 assert.ok(isInternalDestination('equation.5'));
 assert.ok(isInternalDestination([{num:42,gen:0},{name:'XYZ'},null,400,null]));
 assert.equal(isInternalDestination([0,{name:'JavaScript'},1]),false);
 assert.equal(isInternalDestination([0,{name:'XYZ'},'https://example.org',200]),false);
});

test('bracketed numeric and grouped citations expose each label, not intervals or prose', () => {
 const labels = text => citationLabels(text).map(c => [c.label, text.slice(c.start, c.end)]);
 assert.deepEqual(labels('prediction [4] [5]. grasp [8][9]'), [['4','4'],['5','5'],['8','8'],['9','9']]);
 assert.deepEqual(labels('see [4, 12] and [3–6] and [Sch+15b]').map(x => x[0]), ['4','12','3','6','Sch+15b']);
 assert.deepEqual(labels('x in [0.5 m, see text] or [a b]'), []);
});

test('PPO-style bibliography preserves the exact alphanumeric entry', () => {
 const result = referenceAt([line(500,'[Sch+15a]'), line(500,'A different paper'), line(455,'[Sch+15b]'), line(455,' J. Schulman et al. Trust region policy'), line(441,' optimization. In: CoRR, abs/1502.05477 (2015).'), line(408,'[SL06] A different paper')],455);
 assert.equal(result?.text,'[Sch+15b] J. Schulman et al. Trust region policy optimization. In: CoRR, abs/1502.05477 (2015).');
});
