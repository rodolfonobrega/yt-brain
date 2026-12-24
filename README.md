<p align="center">
  <img src="docs/img/icon.png" width="96" alt="yt-brain icon">
</p>

<h1 align="center">yt-brain</h1>

<p align="center">
  <strong>Turn the YouTube videos you watch into knowledge you can use.</strong>
</p>

<p align="center">
  Build your library. Search every transcript. Ask questions. Go straight to the source.
</p>

<p align="center">
  <a href="https://github.com/rodolfonobrega/yt-brain/releases"><strong>Download yt-brain</strong></a>
</p>

![yt-brain desktop application](docs/img/hero.png)

You remember someone explaining exactly what you need. You just can't remember which video it was, or where in the two-hour interview they said it.

**yt-brain makes your YouTube library searchable, organized, and useful long after you've finished watching.**

Collect videos around a topic, search their transcripts, compare ideas across channels, and ask questions grounded in the material you've saved. Every timestamp citation takes you back to the original video, right where the speaker made their point.

It all happens in one desktop app. You can start collecting videos, searching transcripts, and taking notes without connecting an AI provider.

## See it in action

![yt-brain workflow from discovering videos to asking questions](docs/img/workflow.gif)

## Give every topic its own workspace

Learning Rust? Researching a business idea? Working through a photography course?

Create a separate project for each topic and keep your sources, notes, and research organized. Rename or delete projects whenever you need to.

Every project has four dedicated spaces.

| Workspace | What you can do |
|---|---|
| **Discover** | Find videos on YouTube and import links or playlists. |
| **Library** | Organize videos, search transcripts, and capture your own insights. |
| **Ask** | Explore your material with AI and verify answers against the original videos. |
| **Export Skill** | Turn selected videos into reusable instructions for AI agents. |

## Discover videos worth keeping

Search YouTube directly inside yt-brain, paste a playlist URL, or bring in a whole collection of video links at once.

- **Search YouTube** by topic, keyword, or video URL.
- **Import playlists** by pasting a YouTube playlist link.
- **Paste multiple URLs** to collect videos you already have bookmarked.
- **Filter by duration and status** to find videos that fit your needs and see what's already in your library.
- **Switch between Grid and List** depending on how you like to browse.
- **Select multiple videos** and add them to your project in one batch.
- **Load more results** to explore up to 50 videos per search.

Found a great series of lectures? Bring the whole selection into your project and start exploring the material.

## Find anything in your Library

Remember a specific phrase, a technical term, or the name of a tool someone recommended?

Search across every saved transcript in your project and jump directly to the relevant moment.

**Transcript keyword search is instant, runs locally, and requires no AI.**

![Library with saved videos and transcript search](docs/img/library-light.png)

### Organize your collection in seconds

Select individual videos or use **Select all** to manage an entire selection.

- Remove multiple videos from a project at once.
- **Move** videos to another project when your research changes direction.
- **Copy** videos between projects when a source belongs in more than one collection.

Your transcripts move or copy with your videos, so you can reorganize your library without waiting for yt-brain to process them again.

### Read, annotate, and revisit

Open the transcript drawer to explore a video at your own pace.

Search within the transcript, click a timestamp to hear the surrounding explanation, and add **tags and personal notes** while the ideas are still fresh.

A useful video becomes even more valuable when you can remember why you saved it.

## Ask questions across your videos

In **Ask**, scan the 16:9 thumbnails in the **Sources** panel, pick the videos you want to compare, and ask a question in your own words.

![Ask with 16:9 source thumbnails and inline AI, model, and reasoning effort controls](docs/img/ask-switcher.png)

Say you're learning Rust.

> What do these three creators recommend for getting started with Rust?

Then follow up naturally.

> Where do they disagree?

> Which approach would work best for someone coming from Python?

> Turn their recommendations into a seven-day study plan.

Ask remembers the conversation while your chat is open, even with chat saving off. With saving on, yt-brain can resume a supported local agent's session when you keep the same videos, agent, and model. That saves tokens and can speed up follow-ups because the agent already has the transcript excerpts.

Want a second opinion? **Switch AI providers, agents, or models right in the Ask header.** With a supported agent, you can also turn up the reasoning effort for a tricky comparison without leaving the conversation.

### Stay in control of your sources

- **Choose individual videos** to focus on a specific set of material.
- Use **All** or **None** to quickly change your source selection.
- **Click timestamp citations** to open the original YouTube video at the relevant moment.
- **Save named chat sessions** to revisit different lines of research within the same project.
- Start a **+ New chat**, switch between saved sessions, or delete sessions you no longer need.

You can always go back to the source and hear exactly what was said.

## Find the right passages, even across long videos

yt-brain searches your transcripts for relevant passages before sending a question to your chosen AI model.

### Fast local search by default

Keyword search runs on your computer. yt-brain draws passages from across your selection so a three-hour interview doesn't crowd out a useful ten-minute tutorial.

### Optional semantic search

Sometimes you remember the idea but can't remember the words the speaker used.

Enable **Embeddings** in Settings to find passages by meaning as well as keywords.

1. Configure an OpenAI-compatible embedding provider and model.
2. Click **Index project** to process your existing collection.
3. Ask questions as usual.

Ask combines both kinds of matches. A question about "cutting costs" can surface a passage about "spending less" alongside exact mentions of "cutting costs."

## Turn your research into a reusable skill

Imagine collecting ten tutorials on a subject, identifying the techniques that matter, and turning them into a set of instructions your AI agent can follow.

That's what **Export Skill** is for.

Choose the videos you want to include, give your skill a name, and review the destination before generating anything.

Here's where you might save a skill based on photography tutorials.

```text
~/.agents/skills/portrait-photography/SKILL.md
```

You stay in control of the final result.

- Select exactly which videos contribute to the skill.
- See the target `SKILL.md` path before generation.
- Preview and edit the generated Markdown.
- Copy the content or save it directly to disk.
- Confirm before overwriting an existing skill.
- Use **Reveal folder** to open the saved location.

It's a practical way to turn hours of tutorials into knowledge you can put to work repeatedly.

## Use the AI you already prefer

Choose your setup in **Settings → AI & Models**.

![AI & Models settings with a live list of local agent models and a reasoning effort selector](docs/img/settings-light.png)

### Locally installed agents

yt-brain can detect and work with supported agents already installed on your computer.

- Claude Code
- Codex CLI
- OpenCode
- Antigravity
- Pi

Use **Re-scan** after installing an agent. Keep its default model or choose from a **live model list** supplied directly by Antigravity, OpenCode, or Pi. For Claude Code and Codex, you can enter a model name yourself.

Where supported, adjust **Reasoning effort** to suit the task. Try a lower setting for a quick recap and a higher one to compare conflicting advice across videos.

### Cloud and local providers

Connect your preferred provider and choose the model that fits your needs.

| Provider | Good for |
|---|---|
| **OpenRouter** | Exploring models from multiple providers through one account. |
| **OpenAI** | Using OpenAI models directly. |
| **Anthropic** | Working with Claude models. |
| **Gemini** | Using Google's Gemini models. |
| **Groq** | Fast inference with supported models. |
| **DeepSeek** | Working with DeepSeek models. |
| **Ollama** | Running models on your own computer. |
| **Custom** | Connecting another OpenAI-compatible endpoint. |

### Your data and privacy

yt-brain stores your library and transcripts on your computer.

When you use AI features, relevant transcript excerpts and prompts are processed by your selected agent or provider. An agent installed on your computer may still communicate with a cloud service.

If you prefer local AI processing, configure a locally hosted model through Ollama or a compatible endpoint. If you enable embeddings, choose a local embedding provider as well.

## Back up and restore your library

Your research can take months to collect. Keep a copy somewhere safe.

Open **Settings → Storage** to manage your backups.

- **Export backup (.db)** saves a copy of your library database.
- **Restore from backup (.db)** lets you recover a previous library or transfer it to another computer.
- **Backup validation** checks the database before restoration.
- **Safety copy** attempts to preserve your current database before replacing it.

## Make it yours

Choose **Light**, **Dark**, or **System** to match your desktop appearance.

Keyboard shortcuts keep your most-used workspaces within reach.

| Shortcut | Workspace |
|---|---|
| `Ctrl/⌘ + 1` | Discover |
| `Ctrl/⌘ + 2` | Library |
| `Ctrl/⌘ + 3` | Ask |
| `Ctrl/⌘ + 4` | Export Skill |

## Get started

1. [Download yt-brain](https://github.com/rodolfonobrega/yt-brain/releases) for your platform and open the app.
2. Create a project for something you're interested in learning.
3. Open **Discover** and search YouTube, paste video links, or import a playlist.
4. Select the videos you want and add them to your project.
5. Explore the transcripts in **Library** and save your own notes.
6. Connect an agent or AI provider in **Settings** when you're ready to ask questions or generate a skill.

Start with a handful of videos you trust and a question you're genuinely curious about.

**The more you collect, the easier it becomes to find, connect, and reuse what you've learned.**
