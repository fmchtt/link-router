# Link Router

**Abre cada link no navegador certo.** O Link Router se registra como navegador padrão do
sistema (handler de `http`/`https`) e decide, para cada link clicado, em qual navegador ele
abre, com base em regras que você define com **regex**.

- Links do trabalho no Firefox, do GitHub pessoal no Zen, reuniões no Chrome, e o resto onde você quiser.
- Funciona com tudo que abre links pelo navegador padrão do sistema: `xdg-open`, `gio open`,
  apps do KDE e qualquer programa que delegue o link ao desktop.
- Quando nenhuma regra casa, mostra uma janela rápida para escolher o navegador e, se quiser,
  salvar a regra na hora.
- Os navegadores **não são configurados à mão**: são descobertos nos arquivos `.desktop`
  instalados (sistema, Flatpak, Snap e `~/.local/share/applications`).

|  Seletor de navegador | Configurações |
|:---:|:---:|
| ![Seletor de navegador com o campo de regex](docs/picker.png) | ![Janela de configurações com a lista de regras](docs/settings.png) |

> Feito para Linux (desktops que seguem as especificações XDG). Desenvolvido e testado no
> Fedora com KDE Plasma (Wayland); as janelas usam as cores do esquema do Plasma quando existem.

## Como funciona

```
link clicado ──► linkrouter <url>
                    │
                    ├─ alguma regra casa? ──► abre direto no navegador da regra
                    │
                    └─ não ──► janela de escolha ──► abre no navegador escolhido
                                  └─ "sempre abrir" ──► salva a regex como regra
```

Abrir o `linkrouter` **sem URL** (pelo menu de aplicativos ou pelo terminal) mostra a janela de
**configurações**, onde você vê, adiciona, edita e remove regras.

## Instalação

### Requisitos

- Rust **1.89+** (`File::lock`) e `cargo`.
- Para a interface (GPUI), os pacotes de desenvolvimento do sistema. No Fedora:

  ```bash
  sudo dnf install libxkbcommon-x11-devel libxkbcommon-devel wayland-devel \
      fontconfig-devel freetype-devel libxcb-devel
  ```

  Em outras distribuições, instale os equivalentes (Wayland, xkbcommon, fontconfig, freetype e XCB).
- `xdg-utils` (`xdg-mime` e `xdg-settings`), usados para registrar o navegador padrão.

### Compilar e registrar

```bash
git clone https://github.com/fmchtt/link-router.git
cd link-router
cargo install --path crates/app --locked   # instala em ~/.cargo/bin/linkrouter
linkrouter install                         # registra como navegador padrão
```

O `install` grava `~/.local/share/applications/linkrouter.desktop` (com o caminho absoluto do
executável) e guarda o navegador padrão anterior, que passa a ser o `fallback`. Para desfazer:

```bash
linkrouter uninstall                       # restaura o navegador padrão anterior
```

Sem a interface gráfica (só linha de comando; nunca pergunta, usa o `fallback`):

```bash
cargo install --path crates/app --locked --no-default-features
```

## Regras

Toda regra é uma **regex** aplicada à **URL completa**, por exemplo
`^https://github\.com/minha-org/`. A lista é ordenada e **a primeira regra que casa vence**, então
coloque as regras mais específicas antes das mais gerais. A sintaxe é a do crate
[`regex`](https://docs.rs/regex/latest/regex/#syntax) do Rust.

### Regex sugerida

Para não escrever regex à mão, o Link Router sugere uma a partir do link: o **protocolo e o host
exatos**, seguidos de porta, caminho, query ou fragmento. Para `https://git.github.com/abc/abc123`:

```
^https://git\.github\.com(:[0-9]*)?([/?#].*)?$
```

A sugestão aparece já preenchida no seletor (editável), no botão **Gerar de link/domínio** das
configurações e em `linkrouter add --domain`. Sem protocolo (`github.com`), casa `http` e `https`.

- O `^` e o protocolo evitam que o host apareça só dentro de outra URL (`?u=https://github.com`)
  e falsos positivos como `notgithub.com`.
- Os pontos escapados e a fronteira depois do host (porta opcional e depois `/`, `?`, `#` ou o fim)
  evitam hosts parecidos: `github.com.evil.io`, `github.com@evil.io`, `github.com:x@evil.io` e
  `github-com.evil.io` **não** casam a regra de `github.com`. Subdomínios (`gist.github.com`) também não: cada host tem a sua regra.
- Para restringir a um caminho, edite o final: `^https://github\.com/minha-org/.*`.
- O texto é comparado com a URL como veio e com a URL normalizada (esquema e host em minúsculas,
  domínios com acento em punycode).

### Arquivo de configuração

`~/.config/linkrouter/config.toml` (respeita `XDG_CONFIG_HOME`):

```toml
fallback = "firefox.desktop"          # usado quando não dá para perguntar

[[rule]]
pattern = '^https://github\.com/minha-org/.*'
browser = "zen.desktop"

[[rule]]
pattern = '^https://git\\.github\\.com(:[0-9]*)?([/?#].*)?$'
browser = "firefox.desktop"
```

- `browser` é o ID do arquivo `.desktop` (veja `linkrouter browsers`).
- A escrita é atômica e protegida por lock, então vários links clicados ao mesmo tempo não
  corrompem o arquivo. Um arquivo inválido nunca é sobrescrito.
- Uma regra com regex inválida é ignorada, com aviso no `stderr`, e não impede os links de abrirem.
- Versões antigas gravavam `kind = "domain" | "regex"`. Regras `domain` são convertidas na leitura
  (preservando o comportamento: o domínio e seus subdomínios), e o arquivo é regravado no formato
  atual na próxima alteração.

## Uso

### Janela de escolha

Aparece quando nenhuma regra casa.

| Tecla | Ação |
|---|---|
| `↑` / `↓` | muda o navegador selecionado |
| `Enter` | abre no navegador selecionado |
| `1`–`9` | abre direto no navegador de mesmo número |
| `Espaço` | marca/desmarca “Sempre abrir links que casem com a regex” |
| `Tab` | alterna entre a lista e o campo da regex |
| `Esc` | no campo, volta à lista; na lista, cancela |

No campo da regex, `1`–`9` e `Espaço` viram texto e `Enter` abre e salva. Editar a regex marca o
checkbox sozinho; uma regex inválida bloqueia o salvamento e uma regex que não casa com o link
mostra um aviso.

### Janela de configurações

Lista as regras em ordem de prioridade e o navegador de fallback. Digite uma regex (ou um
link/domínio e clique em **Gerar de link/domínio**), escolha o navegador e adicione. **Editar**
leva a regra para o formulário e salva na mesma posição. `Enter` salva e `Esc` cancela a edição ou
fecha a janela.

### Linha de comando

```bash
linkrouter                                   # abre as configurações (ou lista as regras, sem tela)
linkrouter <url>                             # abre a URL pelas regras (é o que o sistema chama)
linkrouter browsers                          # navegadores detectados
linkrouter rules                             # regras em ordem de prioridade
linkrouter add '^https://github\.com/minha-org/' zen   # regex; o navegador aceita parte do nome
linkrouter add --domain git.github.com fire            # gera ^https?://git\.github\.com(:[0-9]*)?([/?#].*)?$
linkrouter remove 2                          # remove a regra de número 2
linkrouter test https://gist.github.com/x    # qual regra casaria, sem abrir nada
linkrouter install | uninstall               # registra / remove como navegador padrão
```

## Comportamento sem interface

- Sem tela (`WAYLAND_DISPLAY`/`DISPLAY` vazios) ou sem GPU/Vulkan, o Link Router não consegue
  perguntar: abre no `fallback` da config (ou no primeiro navegador detectado) e, se esse falhar,
  tenta os demais.
- Se o navegador de uma regra não abre (por exemplo, o programa foi removido), o Link Router avisa
  no `stderr` e cai no seletor. `.desktop` com `TryExec` apontando para um programa inexistente
  é ignorado na descoberta.
- Os ícones vêm do `Icon=` do `.desktop` (tema do KDE, `hicolor`, Flatpak, `pixmaps`); sem ícone,
  a janela mostra a inicial do navegador.
- URLs que começam com `-` são recusadas, para nunca serem interpretadas como opção pelo navegador.
- O próprio `linkrouter.desktop` nunca é listado como navegador, evitando loops.

## Desenvolvimento

```bash
cargo build                                  # com a interface (feature `gui`, padrão)
cargo test                                   # unitários do core + e2e do binário
cargo clippy --all-targets
cargo test --no-default-features -p linkrouter   # caminho sem GPUI
```

```
crates/core   # sem UI: config, matcher de regras, navegadores, ícones, launcher (testes unitários)
crates/app    # binário `linkrouter`: CLI, install, seletor e configurações em GPUI
              # (testes e2e com navegadores falsos, HOME/XDG isolados)
vendor/xattr  # patch temporário necessário para compilar o GPUI com o libc atual
docs/         # capturas de tela do README
```

- `LINKROUTER_TEST_PICK=<id.desktop>[,remember[=<regex>]]|cancel` responde no lugar da janela de
  escolha e é usado pelos testes e2e. Só existe em builds de debug (`cargo build`/`cargo test`);
  o binário de `cargo install` ignora a variável.
- O GPUI muda de API entre versões, por isso a dependência está fixada em `=0.2.2`. O `xattr`
  0.2.3 que ele puxa referencia `libc::ENOATTR`, que deixou de existir nos `libc` recentes; a
  cópia em `vendor/` só troca por `ENODATA` no Linux e pode ser removida quando o GPUI subir para
  um `xattr` >= 1.

## Limitações conhecidas

- **Foco no Wayland:** o compositor pode recusar foco a uma janela aberta sem clique direto
  (token `xdg-activation`).
- **Posição da janela:** no Wayland o cliente não escolhe onde a janela aparece; no KDE dá para
  usar uma regra de janela do KWin.
- **Tempo de abertura** da janela de escolha, que sobe o GPUI a cada link sem regra.
- **Ordem das regras:** ainda não dá para reordenar pela interface; edite o `config.toml`.

## Roadmap

- [x] Core: config, matcher por regex, descoberta de navegadores, launcher
- [x] CLI: handler, `install`/`uninstall`, gestão de regras
- [x] Seletor em GPUI com ícones, teclado, cores do Plasma e campo de regex editável
- [x] Janela de configurações: listar, adicionar, editar e remover regras
- [ ] Reordenar regras e testar uma URL pela janela
- [ ] Acabamento: `PKGBUILD`, ícone próprio, regras de janela do KWin

## Contribuindo

Issues e pull requests são bem-vindos. Antes de abrir um PR, rode `cargo fmt`,
`cargo clippy --all-targets` e `cargo test`.

## Licença

[GPL-3.0-or-later](LICENSE). O `vendor/xattr` mantém as licenças originais (MIT ou Apache-2.0).
