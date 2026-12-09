import { leadingZeroBits, search, sha256, solves } from './proof-of-work';

const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const text = (value: string) => new TextEncoder().encode(value);

describe('proof of work', () => {
  it('hashes the FIPS 180-4 test vectors', () => {
    expect(hex(sha256(text('')))).toBe(
      'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
    );
    expect(hex(sha256(text('abc')))).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    );
    expect(hex(sha256(text('abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq')))).toBe(
      '248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1',
    );
    // Padding on a block boundary, and more than one block.
    expect(hex(sha256(text('a'.repeat(55))))).toBe(
      '9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318',
    );
    expect(hex(sha256(text('a'.repeat(64))))).toBe(
      'ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb',
    );
    expect(hex(sha256(text('a'.repeat(1000))))).toBe(
      '41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3',
    );
  });

  it('counts the zero bits a hash starts with', () => {
    expect(leadingZeroBits(new Uint8Array([0x80]))).toBe(0);
    expect(leadingZeroBits(new Uint8Array([0x00, 0x10]))).toBe(11);
    expect(leadingZeroBits(new Uint8Array([0x00, 0x00, 0x01]))).toBe(23);
    expect(leadingZeroBits(new Uint8Array([0x00, 0x00]))).toBe(16);
  });

  it('finds the first nonce whose hash of "salt:nonce" meets the difficulty', () => {
    const nonce = search('salt', 8, 0, 100_000);
    expect(nonce).not.toBeNull();
    expect(solves('salt', nonce!, 8)).toBe(true);
    for (let tried = 0; tried < nonce!; tried++) expect(solves('salt', tried, 8)).toBe(false);
    expect(search('salt', 8, 0, nonce!)).toBeNull();
    expect(leadingZeroBits(sha256(text(`salt:${nonce}`)))).toBeGreaterThanOrEqual(8);
  });

  it('agrees with an independent SHA-256 on the first nonces', () => {
    // Computed with Python's hashlib.
    expect(search('salt', 8, 0, 100)).toBe(5);
    expect(search('0123456789abcdef', 16, 0, 100_000)).toBe(65777);
  });
});
