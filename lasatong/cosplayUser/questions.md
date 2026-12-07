# 问题清单

按遇到顺序编号。每条都写了：想写什么、试了什么、实际报错、最后怎么处理。
本轮没有需要用户回答的阻塞问题；下面是已经自己绕过的坑，以及两个仍然存疑/受限制的点。

---

## Q1. 递归参数用 `n / 2` 被停机检查拒绝

- 想写：平方求幂 `pow(base, exp) = ... pow(base, exp / 2) ...`。
- 试了：直接递归；给返回值加 `Nat` 注解；把 `/2` 拆成辅助函数。
- 报错：
  ```text
  Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：
  调用 `...pow(base, Div(Var("exp"), Nat(2)))`
  ```
- 处理：加一个 `fuel: Nat` 参数，每次递归 `fuel - 1`；真正的指数继续 `/2`。见 `omega-numera/numera/bignum/power.subl` 的 `powBigFast`。
- 状态：已解决（写法变啰嗦，但可靠）。

---

## Q2. `->` 后直接换行

- 想写：把长分支写成
  ```subl
  is stdlib::Cons(bh, bt) ->
      stdlib::Cons(...)
  ```
- 报错：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> numera/bignum/addsub.subl:19:35
  ```
- 处理：把表达式第一个 token 提到 `->` 同一行，例如 `is ... -> stdlib::Cons(`。
- 状态：已解决。

---

## Q3. `if (cond)` 后直接换行再写表达式/块

- 想写：
  ```subl
  if (count + 1 == size)
      groupDigitsLoop(...)
  else
      groupDigitsLoop(...)
  ```
- 报错：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> numera/digits/digits.subl:125:52
  ```
- 处理：改成 `if (cond) { ... } else { ... }`，`{` 必须和条件同一行。
- 状态：已解决。

---

## Q4. `-> { ... }` 不是语句块，是零参 lambda

- 想写：在 `when` 分支里用块放 `var`。
- 实际：
  ```text
  Warning[W-ARROW-BLOCK]: `->` 后的 `{ ... }` 被解析为 lambda，
  但这里期望 `Nat`；如果要写语句块请使用 `:>`
  Error[E-TYPE-MISMATCH]: 实际 `() => Nat`，期望 `Nat`
  ```
- 处理：后来优先用“块函数体” `fun f(...): T { var ...; ... }`；在 `when` 里如果需要临时变量，按提示尝试 `:>`（见 Q5）。
- 状态：已明白规则。

---

## Q5. 带参数构造子 + `:>` 分支（已确认可用）

- 想写：
  ```subl
  is stdlib::Cons(d, dt) :> {
      var cur = ...
      divModDigits(...)
  }
  ```
- 第一轮实际：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> numera/bignum/div.subl:40:19
  ```
- 第二轮用最小隔离用例重新试了：
  ```subl
  fun probeList(xs: stdlib::List[Nat]): Nat = when(xs) {
      stdlib::Nil -> 0
      is stdlib::Cons(h, t) :> {
          var y = h + 1
          y
      }
  }
  ```
  在带 `.settings`、挂载了 stdlib 的项目目录里 `check` 通过。
- Omega Gambit 里也实际用了这种写法（`gambit/search/search.subl`、`gambit/analysis/analysis.subl`），能编译运行。
- 结论：**带绑定参数的构造子可以配 `:>`；限定构造子也可以**。第一轮那次失败很可能是因为同文件里还有别的解析错误，或者当时分支体的写法不完整。Q5 关闭。
- 状态：已解决。

---

## Q6. 跨模块调用必须写全限定名

- 想写：在 `numera/modular` 里直接调用 `remainderBig`、`addBig`。
- 报错：
  ```text
  Error[E-NAME-UNKNOWN]: 未知函数 `remainderBig`
  Error[E-NAME-UNKNOWN]: 未知函数 `addBig`
  ```
- 处理：写成 `numera::bignum::remainderBig(...)`、`numera::bignum::addBig(...)`。同一目录下的多个 `.subl` 属于同一模块，才可以裸名字互调。
- 状态：已解决（限定名很长，但清楚）。

---

## Q7. 没有逻辑非 `!`

- 想写：`if (a.neg && !b.neg)`。
- 报错：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> numera/signed/signed.subl:54:18
  ```
- 处理：在 `numera/digits` 加了 `boolNot(b) = if (b) False else True`；之后否定写 `boolNot(x)` 或 `x == False`。
- 状态：已解决。

---

## Q8. `normalize(xs)` 的结果不算 `xs` 的结构子项

- 想写：
  ```subl
  fun digitCount(xs) = when(normalize(xs)) {
      Nil -> 0
      is Cons(_, t) -> 1 + digitCount(t)
  }
  ```
- 报错：
  ```text
  Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：
  调用 `numera.digits.digitCount(t#128)`；被调用者形参 [xs]；
  调用者当前可递减参数 []
  ```
- 处理：`digitCount` 直接对输入列表递归；所有调用方先保证传入的是规范形（去掉高位 0）。见 `numera/digits/digits.subl`。
- 状态：已解决（需要调用方守约定）。

---

## Q9. 通过辅助函数形成的互递归不被接受

- 想写：`subBorrow → subOneLimb/subDiffLimb → subBorrow`；`isqrtLoop → isqrtStep → isqrtStepY → isqrtLoop`；`fractionDigits → fractionDigit → fractionDigits`。
- 报错（多个位置，节选）：
  ```text
  Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参（互递归）：
  调用 `numera.bignum.subBorrow(at, bt, <expr>)`；
  被调用者形参 [a, b, borrow]；调用者当前可递减参数 []
  ```
- 处理：把这些链条拆平，让递归调用直接出现在同一个函数里；临时变量改用块函数体。`isqrt` 甚至把收敛判断和下一步内联到同一个函数。
- 状态：已解决。

---

## Q10. `run` 和 `root` 像保留字

- 想写：`var run = ...`、`var root = ...`。
- 报错：
  ```text
  Error[E-PARSE-EXPECTED-IDENT]: 期望标识符
    --> numera/demo/demo.subl:295:9
  ```
- 处理：改成 `collatzResult`、`rootVal`。
- 状态：已解决（不确定完整保留字列表，wiki 没列）。

---

## Q11. Node 递归深度：纯函数循环会栈溢出

- 想写：`perfectNumbersUpTo(10000)`、`armstrongBelow(10000)` 这种逐个数扫描。
- 实际：
  ```text
  RangeError: Maximum call stack size exceeded
    at numera_primes_natPow ...
  ```
  表面像 `natPow` 出错，实际是外层递归 10000 层把栈撑爆。
- 处理：完全数范围降到 1000；自幂数扫描改成分块（每块 500，外层 20 块）。见 `numera/dynamics/dynamics.subl` 的 `armstrongChunks`。
- 状态：已绕过。**限制**：没有尾调用优化，循环深度要自己控制；这是本项目最让我难受的一点。

---

## Q12. 除法结果为 0：我自己的比较 bug

- 想写：`1000 / 7 = 142 余 6`。
- 实际：`0` 余 `1000`。
- 排查：`isZeroBig(7)` 单独测是 false；最后发现 `compareBig` 只比较最高位，没先比较位数，于是 `5 > 10`，`quotientDigit` 永远得到 0。
- 处理：`compareBig` 先比 `digitCount`，位数相同再逐位比较。见 `numera/bignum/compare.subl`。
- 状态：已解决。这不是语言问题，是我自己的实现 bug，但值得记下来。

---

## Q13. `var x = a / 2` 可能推成 `Rat`

- 想写：
  ```subl
  var total = width - strLength(s)
  var left = total / 2
  ```
- 报错：
  ```text
  Error[E-TYPE-MISMATCH]: 实际 `Rat`，期望 `Nat`
    --> numera/text/text.subl:27:13
  ```
- 处理：显式标注 `var total: Nat = ...`、`var left: Nat = total / 2`；或者用 `numera::digits::natDiv2`。
- 状态：已解决（`/` 的默认类型是 `Rat`，只有期望类型是 `Nat`/`Int` 时才整除）。

---

## Q14. 把 Nat 传给期望 Big 的函数

- 想写：`if (isEvenBig(exp))`，其中 `exp: Nat`。
- 报错：
  ```text
  Error[E-TYPE-MISMATCH]: 实际 `Nat`，期望 `stdlib.List[Nat]`
    --> numera/bignum/power.subl:31:9
  ```
- 处理：用 `numera::digits::natMod2(exp) == 0`。`isEvenBig` 是给大数用的。
- 状态：已解决（错误信息指到 `if`，第一眼有点误导，实际是条件里实参类型不对）。

---

## Q15. `var x = if (cond)` 换行

- 想写：
  ```subl
  var sum2 = if (positive)
      subBig(sum, term)
  else addBig(sum, term)
  ```
- 报错：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> numera/series/series.subl:133:37
  ```
- 处理：`var sum2 = if (positive) { ... } else { ... }`。
- 状态：已解决。

---

## 仍然存在的限制（不是阻塞，但影响设计）

1. **没有尾调用优化**：所有循环都要靠递归，深度上千就可能爆栈（Q11）。大数算法本身深度浅，问题主要出在“逐项扫描”。
2. **列表归纳证明不可用**：`stdlib` 自己用 `axiom` 标注容器后件；我也照做，并在注释里标明是假设。
3. **没有 `%`、一元负号、字符串插值、字符下标**：前三个 wiki 已写；字符下标是我读 stdlib 后确认没有的，所以项目刻意避开文本解析。
4. **`when` 分支的排版规则**比常见语言严格：`->` 后不能裸换行，`if` 条件后不能裸换行，`-> {` 是 lambda，要块用 `:>` 或块函数体。
5. **保留字列表不完整**：`run`、`root` 至少不能当变量名；wiki 没有集中列出，只能撞到再改。
---

# 第二个项目：Omega Gambit（国际象棋）

## Q16. `&&` / `||` 挂在行尾，在块函数体里解析失败

- 想写：
  ```subl
  if (a == 0 &&
      b == 1) True else False
  ```
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> gambit/attacks/attacks.subl:34:72
  ```
- 同样的写法在 `gambit/tests/tests.subl:126` 也出现过。
- 处理：把整个条件放一行，或改成 `if (...) { } else if (...) { }` 链。
- 状态：已解决。

## Q17. `when` 分支里的 `-> { ... }` 又被当成 lambda

- 想写：在走法循环里用块更新 alpha/beta。
- 实际：
  ```text
  Warning[W-ARROW-BLOCK]: `->` 后的 `{ ... }` 被解析为 lambda...
  Error[E-TYPE-MISMATCH]: 实际 `() => Int`，期望 `Int`
    --> gambit/search/search.subl:60:30
  ```
- 处理：改用 `is stdlib::Cons(m, t) :> { ... }`。Q5 已确认这种写法可用。
- 状态：已解决。

## Q18. `file - 1` 的 Nat 下溢风险，导致棋盘镜像

- 想写：`rowTextLoop` 从 file 7 倒着打印到 0。
- 实际：起始 file 7、remaining 8，最后一次递归在 remaining 变 0 之前会算 `file - 1`，file 已经是 0，Nat 下溢；同时输出方向也反了，白方底线显示成 `R N B K Q...`。
- 处理：改成从 file 0 正着走到 7，remaining 控制 8 次，避免减法。
- 状态：已解决（自己的 bug）。

## Q19. perft 3 多 80：兵的双步推进穿过了被占的中间格

- 想写：`f2-f4` 只有在 f3、f4 都空时才合法。
- 实际：perft 1/2 正确，3 得到 `8982` 而不是 `8902`。divide 显示每个马走法都多 20；进一步看是 `1.Nf3` 后白方仍有 `f2-f4`，而 f3 被马占着。
- 原因：双步推进只检查了 `from+16` 空，没检查 `from+8` 空。
- 处理：`moves.subl` 的 `pawnMoves` 增加 `getSq(board, one) == 0` 条件。修后 perft 4 也变成 `197281`。
- 状态：已解决（自己的 bug，divide 工具立功）。

## Q20. 评估函数把黑兵前进奖励算反

- 想写：白兵按 rank 加分，黑兵按 `7-rank` 加分。
- 实际：初始局面 `evaluateWhite` 返回 `+96` 而不是 0，搜索因此偏爱 `h2-h4`。
- 原因：黑兵 bonus 写成了 `0 - ((7-r)*6)`，随后 `pieceScore` 又对黑方取负，负负得正。
- 处理：黑兵 bonus 直接返回 `(7-r)*6`，由 `pieceScore` 统一取负。
- 状态：已解决（自己的 bug）。

## Q21. 没有 `else` 的 `if` 分支必须是 `Null`，不能是 `IO[Null]`

- 想写：
  ```subl
  if (cond) {
      render::printBoard(next)
  }
  ```
- 实际：
  ```text
  Error[E-TYPE-MISMATCH]: 没有 `else` 的 `if` 分支必须是 `Null`
    --> gambit/game/game.subl:89:9
  ```
- 处理：加 `else` 分支，或把两条路径都写成 `do { ... }` / 递归调用。
- 状态：已解决。

## Q22. 块里连续写多个 IO，只有最后一个执行

- 想写：在 `if` 分支里先 `print("")` 再 `print(...)` 再 `printBoard`。
- 实际：
  ```text
  Warning[W-UNUSED-IO]: 该 `IO` 动作没有连接到块的结果，不会被执行
    --> gambit/game/game.subl:53:9
  ```
- 处理：把分支体写成 `do { print(...); print(...); ... }`。
- 状态：已解决（和第一轮的 `W-UNUSED-IO` 是同一类问题）。

## Q23. `printDivisions` 里用了错误的局面

- 想写：divide 的每一行用当前根局面的 SAN。
- 实际：一开始固定用了 `gambit::game::initialPosition()`，自定义局面会生成错误 SAN。
- 处理：把 `pos` 作为参数传进 `printDivisions`。
- 状态：已解决（自己的 bug）。

## 仍然存在的限制（Omega Gambit 视角）

1. **没有尾调用优化**：perft 深度 4 递归深度只有 4，但逐层循环仍靠递归；本项目没有爆栈，但更深的搜索（5+ 层）必须改用显式层或分块。
2. **持久列表索引是线性的**：8×8 行列表已经比 64 元素扁平表好，但每次落子仍要复制两行。perft 4 约 3 秒，搜索深度 3 约 0.5 秒，可用但不快。
3. **没有位运算**：易位权只能当 1/2/4/8 的整数，用 `hasRight` 做除模检查，不能写 `rights & 1`。
4. **`when` 分支块必须用 `:>`**：`-> { }` 是 lambda。这个规则在搜索循环里反复出现。
5. **保留字/标识符**：`run`、`root` 不能当变量名（第一轮 Q10）；本轮没再撞到新的。

---

# 第三个项目：Omega Loom（音乐理论 / 四声部）

## Q24. `root` 作为结构体字段名也会解析失败

- 想写：
  ```subl
  struct Chord(root: loom::pitch::Pitch, quality: ChordQuality)
  ```
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-IDENT]: 期望标识符
    --> loom/chord/chord.subl:26:14
  ```
- 处理：字段改名为 `rootPitch`，局部变量/参数也不能叫 `root`。第一轮 Q10 已经发现 `var root` 不行，这次确认结构体字段同样不行。
- 状态：已解决。

## Q25. 空构造子不能用 `==` 比较

- 想写：
  ```subl
  fun expectedSemitones(i: Interval): Int {
      if (i.quality == Perfect) ...
      else if (i.quality == MajorQ) ...
  }
  ```
- 实际：编译通过，但运行结果错：`M3` 从 C4 转置得到 `Ebb4`，因为所有 `==` 分支都没有按预期命中，最后落到 diminished 分支，半音数少了 2。
- 处理：改成 `when(i.quality) { Perfect -> ...; MajorQ -> ...; ... }` 模式匹配。
- 教训：空构造子/ADT 值不要依赖 `==`；用 `when`。
- 状态：已解决（这是本轮最重要的语言经验之一）。

## Q26. `stdlib::List<Str>` 写错括号，报“期望命题表达式”

- 想写：`): stdlib::List<Str> {`。
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-PROP-EXPR]: 期望命题表达式
    --> loom/rules/rules.subl:154:22
  ```
- 原因：类型参数要用 `List[Str]`，尖括号 `<...>` 在函数签名后会被当成后置条件/命题。
- 处理：全部改成 `stdlib::List[Str]`。
- 状态：已解决。

## Q27. `var x = if (cond)` 换行

- 想写：
  ```subl
  var inv = if (cond)
      0
  else expr
  ```
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> loom/render/render.subl:18:78
  ```
- 处理：`var inv = if (cond) { 0 } else expr`。
- 状态：已解决（第一轮 Q15 的重复出现）。

## Q28. `is Cons(...) -> { var ... }` 在生成器里被当成 lambda

- 想写：在 `generateLoop` 的分支里用块保存候选。
- 实际：
  ```text
  Warning[W-ARROW-BLOCK]: `->` 后的 `{ ... }` 被解析为 lambda...
  Error[E-TYPE-MISMATCH]: 实际 `() => Generated`，期望 `Generated`
    --> loom/generate/generate.subl:219:37
  ```
- 处理：改成 `is stdlib::Cons(chord, rest) :> { ... }`。
- 状态：已解决（Q17 的重复）。

## Q29. 和声音名里的八度是显示噪声

- 想写：`chordSymbol` 输出 `C4`、`A4m`。
- 实际：音乐家习惯看 `C`、`Am`；八度在四声部表里由具体音高行负责。
- 处理：新增 `pitchNameNoOctave`，和弦符号只用音名+升降号+质量。
- 状态：已解决（设计调整）。

## Q30. 自己把 C4 算成 MIDI 48

- 想写：科学音高 `C4 = 60`。
- 实际：一开始 `pitchMidi = octave * 12 + ...`，C4 得 48；虽然相对音程不受影响，但所有绝对音域判断都偏移了一个八度。
- 处理：改成 `(octave + 1) * 12 + ...`。
- 状态：已解决（自己的 bug）。

## Q31. 转置时升降号公式漏了八度偏移

- 想写：`C4 + M3 = E4`。
- 实际：输出 `E?4`；`transposePitch` 里计算 alter 时用了 `newOctave*12`，而 `pitchMidi` 已经改成 `(octave+1)*12`。
- 处理：统一用 `(newOctave + 1) * 12`。
- 状态：已解决（自己的 bug）。

## Q32. 测试里把 `note(2,4)` 当成 D4

- 想写：用 D4 测和弦外音。
- 实际：`note` 的第一个参数是 letter，`2` 是 E；E 是 C 大三和弦的三音，所以检查当然不报错。
- 处理：改成 `note(1,4)`。
- 状态：已解决（自己的测试 bug）。

## 本轮限制

1. **ADT 相等**：不要用 `==` 比较空构造子/质量值；用 `when`。
2. **字段名保留字**：`root` 不能做字段名/变量名；未知的保留字列表只能撞到再改。
3. **排版规则仍然严格**：`->` / `if` 后裸换行会失败，块分支必须 `:>`。
4. **生成器是贪心的**：它枚举候选 voicing，取第一个满足局部与前后规则的；找不到就返回 `ok=False` 和具体消息。没有做完整回溯。
5. **证明层没有强行覆盖音乐规则**：音高容器/规则检查是运行期函数；契约只用于自然的小整数前置条件，复杂规则用运行时检查并如实输出。

---

# 第四个问题轮：Omega Forge

## Q33. 模块名 `package` 不能用

- 想写：`forge/package/package.subl`，类型路径 `forge::package::Package`。
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-RPAREN]: 期望 `)`
    --> forge/registry/registry.subl:7:22
  ```
  单独检查 `pkg` 文件时也出现类型未知；把目录/模块改名为 `pkg` 后，`forge::pkg::Package` 正常。
- 结论：`package` 至少不能作为模块路径/类型名的一部分；和第一轮 `root` 一样，保留字列表不完整。
- 处理：模块目录改名 `pkg`，类型仍叫 `Package`。
- 状态：已解决。

## Q34. `List<...>` 又写错括号

- 想写：`stdlib::List<forge::pkg::Package>`。
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-RPAREN]: 期望 `)`
    --> forge/registry/registry.subl:7:22
  ```
- 处理：类型参数是 `[ ]`，改成 `stdlib::List[forge::pkg::Package]`。这是 Q26 的重复，说明这个错误在我手里很容易复发。
- 状态：已解决。

## Q35. `when` 分支里 `-> { var ... }` 还是 lambda

- 想写：在构建计划里用块计算 batch 宽度。
- 实际：
  ```text
  Warning[W-ARROW-BLOCK]: `->` 后的 `{ ... }` 被解析为 lambda...
  Error[E-TYPE-MISMATCH]: 实际 `() => Nat`，期望 `Nat`
    --> forge/plan/plan.subl:55:30
  ```
- 处理：`is stdlib::Cons(h, t) :> { ... }`。
- 状态：已解决（Q17/Q28 的重复）。

## Q36. `if (cond)` 后换行继续出现

- 想写：
  ```subl
  if (a.loInc == False || b.loInc == False)
      rangeConstrain(...)
  else a
  ```
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-EXPR]: 期望表达式
    --> forge/rangeops/rangeops.subl:63:51
  ```
- 处理：`{ ... }` 块。
- 状态：已解决（Q15/Q27 的重复）。

## Q37. 图批次里用了“缩小后的 remaining”，循环没被发现

- 想写：`readyNodes` 遍历 remaining，每个节点检查依赖是否还在 remaining。
- 实际：递归时把 `remaining` 换成了 tail，导致 D 的依赖 E 被误判为“已构建”，循环 D-E 被当成正常批次。
- 处理：`readyNodesLoop(all, rest)`，检查依赖时始终用完整 `all`。
- 状态：已解决（自己的 bug）。

## Q38. verify 也犯了同样的“缩小列表”错误

- 想写：`allDepsSatisfied(selected)` 检查每个选定包的依赖是否都满足。
- 实际：递归到 tail 后，早先选中的包（例如 C）不在 `selected` 里，B 的 `C ^1.0` 被误判，`verify: FAIL`。
- 处理：`allDepsLoop(all, rest)`，依赖检查用完整 `all`。
- 状态：已解决（自己的 bug）。

## 本轮限制

1. **保留字**：`package` 不能做模块名；`root` 不能做变量/字段名（跨项目经验）。未知保留字只能撞到再改。
2. **类型括号**：`List[T]`，不要写 `List<T>`；后者会被当成后置条件/命题。
3. **分支块**：`when` 里要语句块必须 `:>`；`-> {` 是 lambda。
4. **解析器是显式状态 DFS**：不是完整 SAT/CDCL，只做版本选择回溯；复杂依赖图可能受 fuel=4000 限制。
5. **lockfile 是文本拼接**：包名/依赖字符串没有转义机制；测试数据只用简单 ASCII 名称。
6. **没有外部 manifest 解析**：没有字符级解析 API，清单用代码 ADT 表示，这是语言限制下的设计选择。
---

# 第五个项目问题：Omega Foundations

## Q39. 函数调用不能直接作为命题

- 想写：
  ```subl
  axiom MyRational(mySqrt2)
  ∴ MyRational(mySqrt2)
  ```
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-PROP]: 期望命题
  ```
- 处理：谓词改成返回 `Nat` 的指示函数，命题写成等式：
  ```subl
  fun myRational(x: MyReal): Nat = 0
  axiom myRational(myR()) = 1
  ```
- 状态：已绕过。

## Q40. 多变量量词的绑定语法

- 想写：`∀ a b c d e. ...`
- 实际：
  ```text
  Error[E-PARSE-EXPECTED-DOT]: 量词绑定后期望 `.`
  ```
- 处理：嵌套写 `∀ a. ∀ b. ∀ c. ...` 可以解析。
- 状态：语法已解决；但实例化仍有 Q42 的问题。

## Q41. 自定义类型的 `∃` 不能自动构造见证

- 想写：
  ```subl
  ∴ ∃ x. (x : MyReal) ∧ myRational(x) = 1
  ```
- 实际：
  ```text
  Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
  ```
  即使已有 `myRational(S2)=1` 也找不到见证；用带量词公理形式也报 `E-THEOREM-NOT-FOUND`。
- 处理：最终结论写成两个具体见证的析取：
  ```subl
  (Irr(sqrt2) ∧ Irr(sqrt2) ∧ Pow(sqrt2,sqrt2,r) ∧ Rat(r))
  ∨
  (Irr(r) ∧ Irr(sqrt2) ∧ Pow(r,sqrt2,2) ∧ Rat(2))
  ```
- 状态：已绕过；严格意义上不是 `∃` 语法，但语义等价，且没有把结论设成公理。

## Q42. 带函数项的多变量公理不能实例化

- 想写：全称幂组合规则 `∀ a b c d e. Pow(a,b,c) ∧ Pow(a,b*d,e) → Pow(c,d,e)`，然后用 `∵ ... ∴ ...` 实例化。
- 实际：嵌套 `∀` 能解析，但 `∵` 实例化报：
  ```text
  Error[E-THEOREM-NOT-FOUND]: 找不到匹配的定理形式
  ```
  参数包/结构体字段方案也一样。
- 处理：在 L1 使用规则的一个具体实例公理；目标本身仍不是公理。
- 状态：已绕过，未解决。

## Q43. 自定义 ADT 的 `#simp`/归纳不可用

- 想写：
  ```subl
  fun myAddZero(n: MyNat): Null<myAdd(n, Z) = n> {
      #simp[myAdd(n, Z) = n]
  }
  ```
- 实际：
  ```text
  Error[E-STRATEGY-FAIL]: 策略 `#simp` 未能证明命题
  Error[E-CANNOT-PROVE]: 无法证明后件
  ```
- 原因：`#simp` 不展开对象层递归函数；`#peano` 面向内置 `Nat`，没有自定义 ADT 归纳。
- 状态：**阻塞 L2/L3 的核心问题**。

## Q44. 单项目里公理跨模块全局可见

- 现象：删掉 L0 的 `myPow(myR(),mySqrt2(),myTwo())=1` 后，L0 仍然 `check` 通过，因为 L1 的同名/相关公理在项目里可见。
- 处理：删公理测试必须使用“只保留 base + 本层”的隔离副本。
- 状态：已绕过；记录为工程注意事项。

## Q45. 最终定理的语法形态受证明器限制

- 用户要求 `∃ x y z. ...`，但 Q41 导致不能直接构造。
- 处理：用两个具体见证的析取，文档中明确说明语义等价；没有用 `axiom` 直接声明结论。
- 状态：部分满足；是语言证明器表达能力的限制，不是数学上的放弃。

## Q46. L2 的 `mySqrt2Cut` 是占位

- `MyReal` 用 `cut: (MyRat) => Bool` 表示，`mySqrt2Cut` 目前返回 `False`。
- 这是定义骨架，不是 sqrt2 的正确 cut；不能把它当成已完成定义。
- 状态：未完成，明确记录。
---

# 追加问题：显式 ∃ 与命题参数化

## Q47. 显式 `∃ x = witness .` 语法（已修正：可用）

- 之前写错：把显式见证写成了带 `∴` 的语句：
  ```subl
  ∴ ∃ x = mySqrt2(), y = mySqrt2(), z = myR() . ...
  ```
  报：
  ```text
  Error[E-PARSE-EXPECTED-DOT]: 量词绑定后期望 `.`
  ```
- 正确形式是**独立语句**，前面不能加 `∴`：
  ```subl
  ∃ x = mySqrt2(), y = mySqrt2(), z = myR() .
    myIrrational(x) = 1 ∧ myIrrational(y) = 1 ∧
    myPow(x, y, z) = 1 ∧ myRational(z) = 1
  ```
- 实测：自定义 `MyReal`、内置 `Nat`、多绑定、`if` 分支内都通过。
- L0/L1 已改为字面 `∃`。
- 状态：**已解决**。

## Q48. `∀@P` 只有 nullary；具体归纳公式可以应用

- `axiom ∀@P. P`、`axiom ∀@P. P → P`、`axiom ∀ P. P` 都能解析。
- 但 `P(n)`/`P(A)` 作为命题报：
  ```text
  Error[E-PARSE-EXPECTED-PROP]: 期望命题
  ```
  所以通用 Peano 归纳 `∀P. P(0) ∧ ... → ∀n. P(n)` 不能表达。
- **具体性质**的归纳公式可以写成 implication，并用 `∵` 应用：
  ```subl
  ∵ (base ∧ (∀ n. (n:MyNat) → P(n) → P(Succ(n)))) → ∀ n. P(n),
    base,
    (∀ n. ... → ...)
  ∴ ∀ n. P(n)
  ```
  L2 用这条路径真的证明了 `myAddZero`、`myMulZero`。
- 之前 `∴ ∀ n...` 失败，是因为没有把归纳公式作为 `∵` 前提；不是具体归纳完全不可用。
- 状态：**通用谓词归纳不可用；具体归纳可用**。
