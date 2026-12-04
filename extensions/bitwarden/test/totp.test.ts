// Unit tests for totp.ts: RFC 6238 appendix B vectors and Bitwarden's key formats.
// Run: node --test extensions/bitwarden/test/totp.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { base32Decode, formatCode, parseTotp, secondsLeft, totpCode, type TotpSpec } from '../totp.ts'

const spec = (secret: string, algorithm: TotpSpec['algorithm']): TotpSpec => ({
  secret: Buffer.from(secret, 'ascii'),
  algorithm,
  digits: 8,
  period: 30,
  steam: false,
})

test('RFC 6238 vectors', () => {
  const sha1 = spec('12345678901234567890', 'sha1')
  const sha256 = spec('12345678901234567890123456789012', 'sha256')
  const sha512 = spec('1234567890123456789012345678901234567890123456789012345678901234', 'sha512')
  const cases: [number, string, string, string][] = [
    [59, '94287082', '46119246', '90693936'],
    [1111111109, '07081804', '68084774', '25091201'],
    [1234567890, '89005924', '91819424', '93441116'],
    [20000000000, '65353130', '77737706', '47863826'],
  ]
  for (const [t, a, b, c] of cases) {
    assert.equal(totpCode(sha1, t * 1000), a)
    assert.equal(totpCode(sha256, t * 1000), b)
    assert.equal(totpCode(sha512, t * 1000), c)
  }
})

test('base32', () => {
  assert.deepEqual(base32Decode('JBSWY3DPEHPK3PXP'), Buffer.from('48656c6c6f21deadbeef', 'hex'))
  assert.deepEqual(base32Decode('jbsw y3dp-ehpk 3pxp=='), base32Decode('JBSWY3DPEHPK3PXP'))
  assert.equal(base32Decode('not base32!'), null)
  assert.equal(base32Decode(''), null)
})

test('formats Bitwarden stores', () => {
  const bare = parseTotp('JBSWY3DPEHPK3PXP')!
  assert.deepEqual([bare.algorithm, bare.digits, bare.period, bare.steam], ['sha1', 6, 30, false])
  assert.match(totpCode(bare), /^\d{6}$/)

  const uri = parseTotp('otpauth://totp/Example:ada@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example&algorithm=SHA256&digits=8&period=60')!
  assert.deepEqual([uri.algorithm, uri.digits, uri.period], ['sha256', 8, 60])
  assert.match(totpCode(uri), /^\d{8}$/)

  const steam = parseTotp('steam://JBSWY3DPEHPK3PXP')!
  assert.equal(steam.steam, true)
  assert.match(totpCode(steam), /^[23456789BCDFGHJKMNPQRTVWXY]{5}$/)

  assert.equal(parseTotp('otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1'), null)
  assert.equal(parseTotp('otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5'), null)
  assert.equal(parseTotp('not a key: 1890!'), null)
})

test('countdown and display', () => {
  const s = parseTotp('JBSWY3DPEHPK3PXP')!
  assert.equal(secondsLeft(s, 0), 30)
  assert.equal(secondsLeft(s, 29_999), 1)
  assert.equal(secondsLeft(s, 45_000), 15)
  assert.equal(formatCode('123456'), '123 456')
  assert.equal(formatCode('12345678'), '1234 5678')
  assert.equal(formatCode('BCD2F', true), 'BCD2F')
})
