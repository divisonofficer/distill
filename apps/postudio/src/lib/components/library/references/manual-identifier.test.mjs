import assert from 'node:assert/strict';
import { test } from 'node:test';
import { manualIdentifierMessage, parseManualIdentifier } from './selection-reference.js';

test('a pasted link or identifier yields only a DOI or arXiv ID the server can verify', () => {
 assert.deepEqual(parseManualIdentifier('10.1109/ICRA48506.2021.9561234'), { doi: '10.1109/icra48506.2021.9561234' });
 assert.deepEqual(parseManualIdentifier('https://doi.org/10.1080/01691864.2015.1095653.'), { doi: '10.1080/01691864.2015.1095653' });
 assert.deepEqual(parseManualIdentifier('doi: 10.1038/s41586-020-2649-2'), { doi: '10.1038/s41586-020-2649-2' });
 assert.deepEqual(parseManualIdentifier('https://onlinelibrary.wiley.com/doi/10.1002/adma.201903137?af=R'), { doi: '10.1002/adma.201903137' });
 assert.deepEqual(parseManualIdentifier('https://arxiv.org/abs/2612.00432v1'), { arxivId: '2612.00432v1' });
 assert.deepEqual(parseManualIdentifier('https://arxiv.org/pdf/2505.01234.pdf'), { arxivId: '2505.01234' });
 assert.deepEqual(parseManualIdentifier('arXiv: 2505.01234'), { arxivId: '2505.01234' });
 assert.deepEqual(parseManualIdentifier('https://www.alphaxiv.org/abs/2505.01234'), { arxivId: '2505.01234' });
 assert.deepEqual(parseManualIdentifier('2505.01234'), { arxivId: '2505.01234' });
});
test('links without an identifier are reported, never guessed or fetched', () => {
 assert.deepEqual(parseManualIdentifier('https://ieeexplore.ieee.org/abstract/document/9636877'), { error: 'ieee' });
 assert.deepEqual(parseManualIdentifier('https://example.com/paper/42'), { error: 'no-identifier-in-link' });
 assert.deepEqual(parseManualIdentifier('some title'), { error: 'unrecognized' });
 assert.deepEqual(parseManualIdentifier('   '), { error: 'empty' });
 assert.deepEqual(parseManualIdentifier('x'.repeat(601)), { error: 'empty' });
 for (const error of ['ieee', 'no-identifier-in-link', 'unrecognized', 'empty']) assert.ok(manualIdentifierMessage[error]);
});
