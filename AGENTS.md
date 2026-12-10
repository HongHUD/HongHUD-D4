# 主线同步

- 跟主线比对或从主线切新分支前，先执行 `git fetch origin`。以 `origin/main` 为准。
- 本地 `main` 的工作区干净且可快进至 `origin/main` 时，可在 `main` 上执行 `git merge --ff-only origin/main`。
- 本地分支已分叉、领先且有未推送提交，或涉及的工作区有未提交改动时，停止自动同步、覆盖或重置。列出双方独有的提交及未提交文件，交由用户决定处理方式。
