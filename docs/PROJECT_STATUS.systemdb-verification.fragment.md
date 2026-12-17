- System DB：`label-admin add-user bob --role admin` 生成 64 位 token；`GET /audit` 200；`disable-user bob` 后同一 token 立即 401

<!--
  上行是那笔失败 edit（2026-12-12 14:47:51）本应写入 PROJECT_STATUS.md 的内容（该次 edit 把文件截断为 0 字节后挂死）。
  续做时把它补进 PROJECT_STATUS.md 的 `## 验证状态（2026-12-12）` 段即可。
-->
