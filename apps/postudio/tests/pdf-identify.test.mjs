import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';

const vite = await createServer({ server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
const { findIdentifiers, hasIdentifier } = await vite.ssrLoadModule('/src/lib/library/pdf-identify.ts');

test('an arXiv stamp or URL wins over a DOI', () => {
	assert.deepEqual(findIdentifiers('Preprint. arXiv:2607.09329v1 [cs.CV] 10 Jul 2026 doi:10.1000/xyz'), { arxivId: '2607.09329v1' });
	assert.deepEqual(findIdentifiers('see https://arxiv.org/abs/2610.21090'), { arxivId: '2610.21090' });
});
test('a DOI is found and trimmed of trailing punctuation', () => {
	assert.deepEqual(findIdentifiers('https://doi.org/10.1109/CVPR52729.2023.00123.'), { doi: '10.1109/CVPR52729.2023.00123' });
	assert.deepEqual(findIdentifiers('DOI: 10.1145/3544548.3581001)'), { doi: '10.1145/3544548.3581001' });
});
test('no identifier means the owner is asked; bare numbers only count when typed', () => {
	assert.equal(hasIdentifier(findIdentifiers('Free-moving object reconstruction 2002.03236 pages')), false);
	assert.deepEqual(findIdentifiers('2002.03236', true), { arxivId: '2002.03236' });
	assert.deepEqual(findIdentifiers('  arXiv:2002.03236v2 ', true), { arxivId: '2002.03236v2' });
});
await vite.close();
