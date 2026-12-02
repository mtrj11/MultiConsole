# Private releases

The source repository is `mtrj11/MultiConsole`. While it is private, invite each
tester through GitHub and have them accept. Tailscale access is separate.

In MultiConsole, open **Settings → Check for updates**. Under **Private
repository sign-in**, install the official GitHub helper once, then sign in
with your own account. The helper opens a console and browser; follow its
prompts. MultiConsole does not bundle or copy account credentials.

Choose **Download update**, then **Install & restart** when ready. The download
must match GitHub's SHA-256 digest and pass Microsoft Defender. Installation
backs up the frontend and updates its manifest. Games, saves and profiles are
kept. Close games and save edits first. Automatic installation requires a
portable package initialized by Setup.exe; development builds can check versions.

If a release requires a different emulator/multiplayer runtime, use its full
package instead. The app refuses to mix incompatible runtime and frontend files.
If recovery fails, the updater keeps its backup and opens its log instead of
launching an uncertain installation. Keep those files and rerun the updater.

Matching app versions are not required for remote play. Compatible streaming and
controller protocols are required; see [Remote compatibility](REMOTE-COMPATIBILITY.md).

## Publishing an update

1. Bump the workspace version in Cargo.toml. Run the Rust tests, Clippy, and the
   update transaction/restart tests. Build with scripts/build-transfer.ps1.
2. Run scripts/prepare-github-release.ps1. It creates the release manifest,
   frontend and manual update ZIP under dist. Scan the files with Defender.
3. Commit the source, tag that commit with `v` plus its version, and create a
   GitHub release. Upload `multiconsole-desktop.exe`, `multiconsole-update.json`
   and the manual update ZIP. Keep release assets immutable once published.
4. Verify GitHub supplies a SHA-256 digest for both automatic-update assets.
   Mark experimental releases as prereleases; players must opt into previews.

Do not upload initialized installations, games, console keys, saves or connection
identities. Use scripts/package-friends.ps1 for a clean full installation with
the required third-party source and license notices. A GitHub source ZIP alone
is not a ready-to-run package. Publishing a release is separate from committing
source; there is no automatic release or silent install.

A public releases-only repository would remove GitHub sign-in for players while
allowing development to remain private. That is a distribution change, not a
requirement for this private test setup.
