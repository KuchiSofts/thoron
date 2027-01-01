# Verifying downloads

Each Thoron release holds two files for checking the others:

- `SHA256SUMS`, the SHA-256 of every file in the release;
- `SHA256SUMS.minisig`, the signature of `SHA256SUMS`, made with Thoron's minisign key.

Do both checks, always. A checksum alone only proves that your file matches `SHA256SUMS`. The signature
proves that `SHA256SUMS` itself came from Thoron. Together they show that your file is the one Thoron
published.

Releases are published since 0.1.5, and each has `SHA256SUMS` and `SHA256SUMS.minisig` among its files. The
first check takes about five minutes; later ones take one.

## The public keys

| What | Public key |
|---|---|
| minisign, for `SHA256SUMS` | `RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf` |
| Archived APT test repository (OpenPGP fingerprint) | `82F8C3647375F9842EECD9F74CA0C6EA3B45335B` |

The [public keys](https://github.com/KuchiSofts/thoron/tree/main/docs/release/keys) are in the repository.
For Windows 11 downloads, compare the minisign key with the one in the
[README](https://github.com/KuchiSofts/thoron#verifying-downloads) and the release notes. If the
value you see differs between them, stop and report it
([Privacy and security](Privacy-and-security#report-a-vulnerability)).

You do not check updates by hand. The updater checks every update against the update manifests' public key,
which is built into Thoron ([Updates](Updates#how-it-works)).

## On Windows

1. From the same release, download `SHA256SUMS` and `SHA256SUMS.minisig` into the folder that holds your
   download (usually Downloads).
2. Once: download `minisign-0.12-win64.zip` from
   [minisign's releases](https://github.com/jedisct1/minisign/releases), open it, and copy `minisign.exe`
   from its `minisign-win64\x86_64` folder into the same folder. On an ARM64 PC, copy it from `aarch64`.
3. Open that folder in File Explorer, right-click an empty spot and choose **Open in Terminal**. Run:

   ```powershell
   .\minisign.exe -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf
   ```

   It must answer `Signature and comment signature verified`. If it says anything else, delete the files and
   do not run them.
4. Compare your file with the list. Put its name in the first line and run the four lines:

   ```powershell
   $file = "thoron-<version>-win-x64-avx2-portable.zip"
   $line = Select-String -Path SHA256SUMS -Pattern ("  " + [regex]::Escape($file) + "$") | Select-Object -First 1
   $have = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLower()
   if ($line -and $line.Line.Split(" ")[0] -eq $have) { "OK: $file is the published file" } else { "NOT the published file: do not run it" }
   ```

   `OK` means the file is the one in the signed list.

If you only want to see the hash, `Get-FileHash .\<file> -Algorithm SHA256` prints it. Compare it with your
file's line in `SHA256SUMS`, letter by letter (`Get-FileHash` prints capitals, the list small letters).

## On Ubuntu

You can verify a Windows download on Ubuntu. In the folder of your download, with `SHA256SUMS` and
`SHA256SUMS.minisig` beside it, run the following commands.

```bash
sudo apt install minisign                                   # once
minisign -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf
sha256sum --check --ignore-missing SHA256SUMS
```

minisign must answer `Signature and comment signature verified`, and `sha256sum` must print `OK` after your
file's name. Anything else: delete the files and do not install them.

## The APT repository's key

> **Archived.** Linux development is paused. There is no public APT repository.
> The following steps document the test setup and do not apply to Windows downloads.

```bash
curl -fsSLo /tmp/thoron-archive-keyring.gpg https://github.com/KuchiSofts/thoron/releases/download/apt/thoron-archive-keyring.gpg
gpg --show-keys /tmp/thoron-archive-keyring.gpg
```

The fingerprint it shows must be `82F8C3647375F9842EECD9F74CA0C6EA3B45335B`. The rest of the steps are on
[Install on Linux](Install-on-Linux#updates-through-apt). From then on apt refuses an index that is not signed
by that key, one that was changed, and one past its expiry date.

## Why the programs still show a warning

Thoron's Windows programs are not Authenticode-signed yet, so Windows SmartScreen may show "Windows protected
your PC" or an unknown publisher. The checks on this page are how you know the file is genuine until then.
After they pass, choose **More info**, then **Run anyway**.

How the keys are made, kept and used:
[KEYS.md](https://github.com/KuchiSofts/thoron/blob/main/docs/release/KEYS.md).
