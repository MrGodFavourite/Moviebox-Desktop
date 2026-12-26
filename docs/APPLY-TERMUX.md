# Apply the fix with Termux (from zero)

1. Install **Termux** from F-Droid and open it.
2. Download `Moviebox-Desktop-fixed.zip` to your phone's Download folder.
3. Run these one line at a time:

```bash
pkg update -y
pkg install -y git gh unzip
termux-setup-storage
```

Tap **Allow**, then log in to GitHub (choose HTTPS, then web browser):

```bash
gh auth login -s workflow
gh auth setup-git
git config --global user.name "MrGodFavourite"
git config --global user.email "MrGodFavourite@users.noreply.github.com"
```

4. Get your repo and copy the fixed files over it:

```bash
cd ~
gh repo clone MrGodFavourite/Moviebox-Desktop
unzip -o ~/storage/downloads/Moviebox-Desktop-fixed.zip -d ~/fixed
cp -r ~/fixed/Moviebox-Desktop-main/. ~/Moviebox-Desktop/
```

5. Upload on a test branch, so `main` stays safe:

```bash
cd ~/Moviebox-Desktop
git checkout -b fix-build
git add -A
git commit -m "Fix build and bugs, new README"
git push -u origin fix-build
gh workflow run build-linux.yml --ref fix-build -f release_type=artifact-only
```

6. Watch it with `gh run watch` (pick the newest run).

**If it fails:** run `gh run view --log-failed > ~/storage/downloads/errors.txt` and send `errors.txt` to the AI with this ZIP and `HANDOFF.txt`.

**If both builds pass:** merge it.

```bash
git checkout main
git merge fix-build
git push
```
