# To do

- [ ] Find why every Sessions bar reordered at once without a build swap (18/12 at 21:13:51, 21:28:51 and 21:55:37; no card gone, cause not logged; 23/12: a renamed session no longer moves its card, one way it could happen, not proven to be this one)
- [ ] VCX inside my-hub on his phone: hear the spoken Next lines, follow each project's progress in pictures as VCX shows them, and drive the Mac from there; the voice's quality comes first, his own is not required (28/12/2026)
- [ ] Later: a camera follows his hands, so he points at a site with a finger while he describes the change (28/12/2026)
- [x] Rethink how the sessions are shown (the Sessions block and the double-⌘ columns), not urgent (23/12/2026)

VCX holds nothing but Rust, and JS, HTML and CSS for the page (decided 2026-12-13), each part shipped on its own:

- [x] CSV charts and the disk cleanup (`chart_csv.py`, `cleanup.py`)
- [x] the trace and conversation archives (`vcx-archive`)
- [x] background runs on the app's provider modules (`vcx-headless`)
- [x] the tests' made-up agents and the stream recorder (`vcx-fixture`); the router report went with the model router it measured
- [x] the `vcx` command and the build and install (`vcx-bundle`)
