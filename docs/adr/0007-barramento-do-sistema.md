# 0007: Biblioteca geral para o barramento do sistema; a bandeja fica sobre o gio

Data: 2026-11-25
Status: aceita

## Contexto

A bandeja fala com os aplicativos pelo D-Bus. A biblioteca pronta de bandeja (`system-tray`) foi lida por dentro e recusada: itens removidos continuavam listados, o clique não chegava a itens como o do Steam e ela não aceitava um barramento privado para os testes. A bandeja foi escrita sobre o D-Bus do gio, que o GTK já traz. Depois vêm notificações, controle de mídia, rede e Bluetooth, todos sobre o mesmo barramento.

## Decisão

Decidido pelo mantenedor em 2026-11-25:

- Daqui em diante, o que precisar do D-Bus usa uma biblioteca geral de D-Bus em Rust (a `zbus`), em vez de código manual sobre o gio.
- A bandeja atual não é reescrita: continua sobre o gio, com os testes em barramento privado.
- No modo janela, dentro de outra sessão, o Koema Shell usa o registro de bandeja que já existe e nunca toma o nome de outro programa. Na sessão real, ele é o registro.
- Os testes nunca usam o barramento da sessão do usuário.

## Por quê

- Uma biblioteca geral gera o código repetitivo de cada serviço novo e é a mais usada no ecossistema.
- Reescrever a bandeja não mudaria nada visível e custaria refazer os testes e a conferência no sistema de verdade.

## Custo aceito

Duas formas de falar com o barramento convivem no Koema Shell até a bandeja ser reescrita, se um dia for. A biblioteca geral traz cerca de duas dezenas de pacotes e um executor assíncrono, que precisa conviver com o laço do GLib.

## Ressalva de 2026-11-27

Decidido pelo mantenedor: o widget de mídia da Ilha, o primeiro caso novo, é escrito à mão sobre o gio, como a bandeja. A escolha da biblioteca geral fica adiada para o primeiro widget que precisar mais dela (bateria, rede, Bluetooth, notificações), e é reavaliada ali.

O que se achou:

- A `zbus` foi reescrita na versão 6 (outubro de 2026) e teve sete versões em seis semanas. Ela funciona com o laço do GLib sem travar a tela, com 12 pacotes novos, e não os cerca de vinte estimados acima.
- Ela não decodifica o `%` num endereço `unix:path=`, e o barramento privado dos testes mora sob o caminho deste repositório, que tem espaços e `+`: os testes teriam de abrir o socket por conta própria.
- Para o widget de mídia, o código sobre o gio tem tamanho parecido e não traz pacote novo.

## Ressalva de 2026-12-04

Decidido pelo mantenedor: o serviço de notificações do Koema Shell é escrito sobre o gio, como a bandeja e a mídia. É o primeiro caso em que o Koema Shell é o serviço chamado, e não só o cliente, mas ele é pequeno, o vigia da bandeja já serve um objeto com o gio, e a `zbus` ainda não abre o barramento privado dos testes sem trabalho extra. A escolha é reavaliada depois, ao tratar do NetworkManager e do BlueZ, que têm muitos objetos e propriedades.

## Ajustes rápidos (2026-12-04)

Decidido pelo mantenedor: os Ajustes rápidos (NetworkManager, BlueZ e logind) são escritos sobre o gio. O gio 0.22 tem o cliente que mantém a cópia da lista de objetos de um serviço (`DBusObjectManagerClient`), lido contra o NetworkManager e o BlueZ de verdade; a `zbus` 6.6 não tem esse cliente, traz pacotes novos e teve oito versões em 45 dias. A provar primeiro: o aviso de propriedade mudada por esse cliente com uma fonte que não é `Send`; se falhar, a assinatura direta do sinal, que a mídia e a bandeja já usam. A escolha é revista se as páginas do Painel de Configurações precisarem de muitas interfaces de uma vez.

## Resultado da prova

O `DBusObjectManagerClient` do gio 0.22 avisa uma fonte que não é `Send` (por `connect_local`): propriedade mudada, objeto novo, o serviço saindo e voltando. Mas, criado sem travar (`new_future`), ele entrega esses avisos no laço principal global do processo, e não no da thread que o criou. No Koema Shell isso funcionaria; nos testes das fontes, cada um com o seu laço e vários em paralelo no mesmo binário, um teste rodaria os avisos do outro na thread errada. A versão que respeita a thread (`new_sync`) trava quem chama até o serviço responder.

Por isso as fontes do barramento do sistema continuam no gio, mas com a assinatura direta dos sinais, como a mídia e a bandeja: `crates/koema-shell/src/system_objects.rs` lê a lista com `GetManagedObjects` e a mantém pelos sinais `InterfacesAdded`, `InterfacesRemoved`, `PropertiesChanged` e `NameOwnerChanged`. A prova fica como teste: `gios_object_manager_client_tells_a_local_source_what_changes_on_the_global_context`, em `crates/koema-shell/tests/bluetooth_dbus.rs`.
