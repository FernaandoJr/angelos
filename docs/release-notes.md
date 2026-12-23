# Release notes

Use the tag as the GitHub release title, such as `v0.14.5`. Write the body in English under the matching `## vX.Y.Z` heading in [CHANGELOG.md](../CHANGELOG.md). GitHub uses that same body for the draft.

## Review the release range

1. Start with the previous published release and the new tag or candidate commit. Read each commit's subject, message, files, and linked PR. Review the diff for behavior, eligibility, settings, and platform caveats that affect users.
2. Compare the trees directly when tags are on different lines of history. Use the tree comparison to distinguish shipped differences from repeated integration commits. Review intervening draft or tag-only versions separately and mention their changes in the first published version that includes them.
3. Check the files attached to the release, using the packaging manifest for a new release. Link each available installer, portable archive, and checksum file by name. Keep tag-only entries in the changelog and label them as such.
4. Resolve author aliases using the GitHub commit and PR records. Credit code authors and human co-authors with plain GitHub mentions such as @FernaandoJr and link their PRs or direct commits. The mentions populate GitHub's Contributors avatar list. Keep recorded AI co-authorship separate. Use the full comparison as the technical history.

## Write the body

- Open with a short headline and one paragraph explaining what users can do or what works better.
- Use **New in this release**, **Bug fixes**, and **Changed** for the applicable sections. Put the most consequential item first and describe visible behavior in plain language.
- Add **Upgrade notes** or **Platform notes** when the reader needs a prerequisite, a migration step, or a known limitation. Include an example or a verified demo when it helps explain a significant feature.
- End with **Downloads**, **Credits**, and **Full changelog**. Link the initial tag's commit history for the first release. Internal-only changes belong in the technical history unless they explain a maintenance release.

The packaging workflow takes the entry from the tagged checkout. Review the resulting draft and verify its assets before publishing. To correct a historical release, apply the same text in the changelog and on GitHub, using a title and body edit that preserves the tag, files, publication status, and dates.

References: [Orca's release notes style](https://github.com/stablyai/orca/blob/main/src/main/bots/bot-template-skills/release-notes-style.ts) and [Orca's public release format](https://github.com/stablyai/orca/releases/tag/v1.4.318).
