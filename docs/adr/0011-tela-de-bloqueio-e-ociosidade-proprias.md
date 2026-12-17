# 0011: A tela de bloqueio e a ociosidade são do Koema, não do hyprlock e do hypridle

Data: 2026-12-08
Status: aceita

## Contexto

O Koema Comp bloqueava a sessão com programas de fora: o `hyprlock` desenhava a tela de bloqueio e o `hypridle` contava a ociosidade, tomava o inibidor de suspensão do logind e respondia por `org.freedesktop.ScreenSaver`. O Koema Comp escrevia a configuração dos dois e só mostrava o protocolo de captura de tela ao executável do `hyprlock`, para ele desenhar o fundo com a foto borrada.

Havia duas saídas: trocar só a tela de bloqueio e manter o `hypridle`, ou trocar as duas.

## Decisão

- A tela de bloqueio é o `koema-lock`, um programa do Koema em GTK4 que fala `ext-session-lock`. O Koema Comp o inicia ao bloquear; só esse `koema-lock` pode bloquear a sessão, e qualquer outro programa nem vê o protocolo de bloqueio.
- A senha é conferida pelo PAM, num serviço próprio (`koema-lock`), por um processo de usuário comum, com os mesmos textos da tela de login.
- A ociosidade é do Koema Comp. Ele conta o tempo (`[idle]` do `koema-comp.toml`) e tem um cliente do logind: o pedido `Lock`, o aviso `PrepareForSleep` e o inibidor de atraso, com que segura a suspensão até a tela de bloqueio estar desenhada. Ele também responde por `org.freedesktop.ScreenSaver`.
- O `hyprlock` e o `hypridle` deixam de ser usados.

## Alternativas descartadas

- **Manter o `hyprlock`, por ora.** Adiar a tela de bloqueio própria deixaria o Koema Comp com uma regra de captura feita só para esse programa. Fazer a do Koema já deu uma tela só, com o texto do PAM da tela de login.
- **Trocar só a tela de bloqueio e manter o `hypridle`.** Foi a recomendação da pesquisa feita antes. Perdeu porque o Koema Comp precisa de um cliente do logind de qualquer modo (`Lock`, `PrepareForSleep`, o inibidor de atraso e o nome `org.freedesktop.ScreenSaver`), e a ociosidade fica mais simples num só lugar do que dividida com um programa de fora.

## Consequências

- O Koema Comp carrega um cliente do logind e o dono de `org.freedesktop.ScreenSaver`; o Koema Shell não tem parte nisso.
- Se a tela de bloqueio morrer, a sessão continua bloqueada, com a tela preta, até outra subir (Super + Esc inicia outra).
- Sem o `koema-lock` instalado não há bloqueio nem suspensão por ociosidade, e o botão Bloquear fica apagado.
- A ligação com a `libpam` é escrita à mão no `koema-lock`; os testes usam um PAM de mentira e nunca conferem uma senha de verdade.
- O travamento da conta depois de três senhas erradas é do `pam_faillock` do sistema, não do Koema.
