# design/
> L2 | 父级: ../CLAUDE.md

AllDown 的视觉底座。数值来自 Magpie 设计参考库，角形改用苹果连续曲率。
变量分三层：上游 Token → AllDown 扩展 → 组件。页面组合写在 ../styles.css。

成员清单
tokens.css: 上游 design-system-reference 的编译产物，逐字复制，禁止修改；摘要记录于 source.json。
extensions.css: 扩展 Token，均为 origin=extension；连续曲率蒙版、macOS 窗口映射、流式侧栏、链接输入、开关与进度尺寸。
components.css: 连续曲率表面机制与原子组件，覆盖 default、hover、focus-visible、active、disabled 五态。
squircle.ts: 连续曲率角形生成器，Figma 角平滑 0.6；只供测试核对，运行期不导入。
source.json: 上游位置、固定提交、许可与 tokens.css 摘要。
design.test.ts: 守门测试；核对上游摘要、角形一致、裸色值与 --p-* 禁令、变量定义、圆角职责与减少动效。

组件只读取语义变量与扩展变量；--p-* 只出现在 tokens.css。
新增视觉值写入 extensions.css，注明职责与来源，再由组件引用。
表面元素自身不画背景与边框。::before 是边缘层，::after 是填充层，两层共用九切片蒙版。
复合阴影原样作用于元素与填充层：元素绘制外层阴影，填充层的蒙版只保留深色内高光。
表面机制只用 :where() 声明，特异性为 0，组件规则无条件覆盖。
圆点、开关与进度条是圆形或胶囊几何，不属于圆角矩形，保留 radius-999。
原生 select 保留系统菜单，外观按设计系统选择器绘制；不复刻网页浮层菜单。
更新上游 Token：在参考库运行 node scripts/tokens.mjs --check，复制 tokens.css，更新 source.json 摘要。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
